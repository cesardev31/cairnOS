/* Firmware UEFI simulado: carga el menú de arranque real y lo ejecuta en la CPU.
 *
 * No emula nada: reserva memoria, coloca las secciones, aplica `.reloc` y entrega
 * tablas UEFI propias con una pantalla, un teclado y discos de mentira.
 *
 * Uso: firmware MENU.efi ANCHO ALTO TECLAS DISCOS [CARPETA segundo…]
 *   TECLAS  segundo:código separados por comas (código = exploración<<16 | letra), o -
 *           delante, ! hace fallar el primer cargador y ? no dice de qué disco salió el menú
 *   DISCOS  bus:ruta|ruta… separados por comas; el primero es el del menú. Una ruta
 *           @archivo es la imagen de otra partición de ese disco
 *   CARPETA donde guardar en PPM la pantalla de cada segundo pedido
 * IDIOMA, en el entorno, es el idioma de la BIOS.
 * Escribe "arranca VOLUMEN RUTA" y los tiempos de los cuadros. */
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <strings.h>
#include <sys/mman.h>
#include <time.h>
#include <unistd.h>

#define EFI __attribute__((ms_abi))
typedef uint64_t Status;
typedef uint16_t Char16;
enum { NOT_FOUND = 14, DISKS = 8, FILES = 16 };

static struct Disk { int bus, count; char files[FILES][96]; uint8_t path[24]; } disks[DISKS];
static struct Part {
    struct { uint32_t id; uint8_t removable, present, partition, read_only, caching; uint32_t block_size, align; uint64_t last; } media;
    struct { uint64_t revision; void *media, *reset, *read; } blocks;
    uint8_t path[24];
    FILE *image;
} parts[DISKS];
static int part_count, reads;
static int disk_count, key_count, shot_count, frames;
static struct { double at; uint32_t code; int used; } keys[32];
static double shots[32], began, last_frame, slowest, total, calm;
static int calm_frames;
static uint32_t width, height, *screen, mode_info[8];
static const char *folder;
static int fail_first;

static double now(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec + t.tv_nsec / 1e9;
}

static void save(double at) {
    char name[256];
    snprintf(name, sizeof name, "%s/%05.2f.ppm", folder, at);
    FILE *out = fopen(name, "wb");
    if (!out) { perror(name); exit(2); }
    fprintf(out, "P6\n%u %u\n255\n", width, height);
    for (uint32_t i = 0; i < width * height; i++) {
        uint8_t rgb[3] = {screen[i] >> 16, screen[i] >> 8, screen[i]};
        fwrite(rgb, 1, 3, out);
    }
    fclose(out);
}

static EFI Status blt(void *self, uint32_t *from, uint32_t op, uint64_t sx, uint64_t sy, uint64_t dx, uint64_t dy,
                      uint64_t w, uint64_t h, uint64_t stride) {
    (void)self;
    if (op != 2 || dx + w > width || dy + h > height || sx + w > stride / 4) { puts("dibujo fuera de la pantalla"); exit(3); }
    for (uint64_t y = 0; y < h; y++) memcpy(screen + (dy + y) * width + dx, from + (sy + y) * (stride / 4) + sx, w * 4);
    double t = now();
    if (!began) began = t;
    else if (frames++ > 1) {
        total += t - last_frame;
        if (t - began > 3.5) { calm += t - last_frame; calm_frames++; }
        if (t - last_frame > slowest) slowest = t - last_frame; }
    last_frame = t;
    while (shot_count && t - began >= shots[0]) {
        save(shots[0]);
        memmove(shots, shots + 1, --shot_count * sizeof *shots);
    }
    return 0;
}

static EFI Status read_key(void *self, uint32_t *key) {
    (void)self;
    for (int i = 0; i < key_count; i++)
        if (!keys[i].used && began && now() - began >= keys[i].at) { keys[i].used = 1; *key = keys[i].code >> 16 | keys[i].code << 16; return 0; }
    return 6;
}

static uint8_t environment[1024];
typedef struct Node { uint64_t revision; void *open, *close, *remove, *read, *write, *position, *seek; uint64_t mode, at; struct Disk *disk; char path[96]; int next; } Node;

static EFI Status close_node(Node *node) { free(node); return 0; }

static EFI Status read_blocks(void *blocks, uint32_t id, uint64_t at, uint64_t size, uint8_t *to) {
    struct Part *part = (struct Part *)((uint8_t *)blocks - offsetof(struct Part, blocks));
    if (id != part->media.id || size % 512 || (uint64_t)to % 4096 || at + size / 512 > part->media.last + 1) { puts("lectura mal pedida"); exit(3); }
    fseeko(part->image, at * 512, SEEK_SET);
    reads++;
    return fread(to, 1, size, part->image) == size ? 0 : 7;
}
static EFI Status variable(const Char16 *name, const uint32_t *guid, uint32_t *attributes, uint64_t *size, char *to) {
    const char *language = getenv("IDIOMA");
    (void)attributes;
    if (name[0] != 'P' || guid[0] != 0x8be4df61 || !language || strlen(language) >= *size) return NOT_FOUND;
    strcpy(to, language);
    *size = strlen(language) + 1;
    return 0;
}

#define GRUBENV "\\EFI\\BOOT\\grubenv"
static EFI Status seek_node(Node *node, uint64_t at) { node->at = at; return 0; }
static EFI Status write_node(Node *node, uint64_t *size, const uint8_t *data) {
    if (node->mode != 3 || node->at + *size > sizeof environment) { puts("escritura fuera de lugar"); exit(3); }
    memcpy(environment + node->at, data, *size);
    node->at += *size;
    printf("estado %.6s\n", strstr((char *)environment, "\ncairn_menu=") + 12);
    return 0;
}

/* Entradas de una carpeta, deducidas de las rutas; puede repetir, como nadie promete orden. */
static EFI Status read_node(Node *node, uint64_t *size, uint8_t *info) {
    if (!strcasecmp(node->path, GRUBENV)) {
        if (*size > sizeof environment - node->at) *size = sizeof environment - node->at;
        memcpy(info, environment + node->at, *size);
        node->at += *size;
        return 0;
    }
    size_t prefix = strlen(node->path);
    static const char *const fixed[] = {".", ".."};
    memset(info, 0, *size);
    const char *name = NULL;
    size_t length = 0;
    int folder_entry = 1;
    if (node->next < 2) { name = fixed[node->next]; length = strlen(name); node->next++; }
    while (!name && node->next - 2 < node->disk->count) {
        const char *file = node->disk->files[node->next++ - 2];
        if (strncasecmp(file, node->path, prefix) || file[prefix] != '\\') continue;
        name = file + prefix + 1;
        length = strcspn(name, "\\");
        folder_entry = name[length] == '\\';
    }
    if (!name) { *size = 0; return 0; }
    *(uint64_t *)(info + 72) = folder_entry ? 0x10 : 0x20;
    for (size_t i = 0; i < length; i++) ((Char16 *)(info + 80))[i] = name[i];
    *size = 82 + length * 2;
    return 0;
}

static EFI Status open_node(Node *from, Node **to, const Char16 *name, uint64_t mode, uint64_t attributes) {
    char path[96] = "";
    (void)attributes;
    for (int i = 0; name[i] && i < 95; i++) path[i] = name[i];
    if (mode != 1 && (mode != 3 || from->disk != disks || strcasecmp(path, GRUBENV))) { puts("el menú intentó escribir en un disco"); exit(3); }
    size_t length = strlen(path);
    for (int i = 0; i < from->disk->count; i++) {
        const char *file = from->disk->files[i];
        if (strncasecmp(file, path, length) || (file[length] && file[length] != '\\')) continue;
        *to = malloc(sizeof **to);
        **to = *from;
        strcpy((*to)->path, path);
        (*to)->next = 0;
        (*to)->mode = mode;
        (*to)->at = 0;
        return 0;
    }
    return NOT_FOUND;
}

static struct { uint64_t revision; void *open; struct Disk *disk; } volumes[DISKS];
static EFI Status open_volume(void *volume, Node **root) {
    *root = malloc(sizeof **root);
    **root = (Node){1, open_node, close_node, NULL, read_node, write_node, NULL, seek_node, 1, 0, ((typeof(&volumes[0]))volume)->disk, "", 0};
    return 0;
}

static EFI Status allocate(uint32_t kind, uint64_t size, void **memory) {
    (void)kind;
    /* Llena de basura: el menú no puede suponer que viene a cero. */
    *memory = malloc(size);
    memset(*memory, 0xa5, size);
    return 0;
}
static EFI Status release(void *memory) { free(memory); return 0; }
static EFI Status stall(uint64_t us) { usleep(us); return 0; }
static EFI Status nothing(void) { return 0; }

static struct { uint32_t revision; void *parent, *system, *device; } self_image;
static EFI Status protocol(void *handle, const uint32_t *guid, void **found) {
    if (guid[0] == 0x5b1b31a1) { *found = &self_image; return 0; }
    for (int i = 0; i < part_count; i++) if (handle == &parts[i]) {
        if (guid[0] == 0x964e5b21) { *found = &parts[i].blocks; return 0; }
        if (guid[0] == 0x09576e91) { *found = parts[i].path; return 0; }
        return NOT_FOUND;
    }
    long index = (struct Disk *)handle - disks;
    if (index < 0 || index >= disk_count) return NOT_FOUND;
    if (guid[0] == 0x964e5b22) { *found = &volumes[index]; return 0; }
    if (guid[0] == 0x09576e91) { *found = disks[index].path; return 0; }
    return NOT_FOUND;
}
static EFI Status handles(uint32_t kind, const uint32_t *guid, void *key, uint64_t *count, void ***found) {
    (void)kind; (void)key;
    if (guid && guid[0] == 0x964e5b21) {
        *found = malloc(sizeof(void *) * (part_count + 1));
        for (int i = 0; i < part_count; i++) (*found)[i] = &parts[i];
        *count = part_count;
        return 0;
    }
    *found = malloc(sizeof(void *) * disk_count);
    /* Del último al primero: el volumen del menú no tiene por qué salir antes. */
    for (int i = 0; i < disk_count; i++) (*found)[i] = &disks[disk_count - 1 - i];
    *count = disk_count;
    return 0;
}
static struct { void *query, *set, *blt; void *mode; } graphics;
static struct { uint32_t count, current; void *info; } mode;
static EFI Status locate(const uint32_t *guid, void *key, void **found) {
    (void)key;
    if (guid[0] != 0x9042a9de || !width) return NOT_FOUND;
    *found = &graphics;
    return 0;
}

static EFI Status load(uint8_t policy, void *parent, uint8_t *path, void *source, uint64_t size, void **image) {
    static char started[128];
    (void)policy; (void)parent; (void)source; (void)size;
    int disk = path[4], at = 0;
    const uint8_t *file = path + 12;
    if (file[0] != 4 || file[1] != 4) { puts("ruta de dispositivo mal formada"); exit(3); }
    int length = file[2] | file[3] << 8;
    if (memcmp(file + length, (uint8_t[]){0x7f, 0xff, 4, 0}, 4)) { puts("ruta de dispositivo sin final"); exit(3); }
    for (; ((Char16 *)(file + 4))[at]; at++) started[at] = ((Char16 *)(file + 4))[at];
    started[at] = 0;
    printf("arranca %d %s\n", disk, started);
    if (fail_first) { fail_first = 0; began = 0; frames = 0; return NOT_FOUND; }
    *image = started;
    return 0;
}
static void summary(void) {
    if (reads) printf("lecturas %d\n", reads);
    if (frames > 2) printf("cuadros %d, media %.1f ms, peor %.1f ms, en reposo %.1f ms\n", frames, total / (frames - 2) * 1e3, slowest * 1e3, calm_frames ? calm / calm_frames * 1e3 : 0);
}
static EFI Status start(void) { summary(); exit(0); }
static EFI Status leave(void *image, uint64_t status) { (void)image; printf("falla con %#lx\n", status); exit(4); }

static void *place(const char *name) {
    FILE *file = fopen(name, "rb");
    if (!file) { perror(name); exit(2); }
    static uint8_t raw[32 << 20];
    size_t size = fread(raw, 1, sizeof raw, file);
    fclose(file);
    uint8_t *coff = raw + *(uint32_t *)(raw + 0x3c) + 4, *optional = coff + 20;
    if (size < 512 || memcmp(raw, "MZ", 2) || *(uint16_t *)optional != 0x20b || *(uint16_t *)(optional + 68) != 10) { puts("no es un programa UEFI"); exit(2); }
    uint32_t image = *(uint32_t *)(optional + 56);
    uint8_t *base = mmap(NULL, image, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    uint8_t *section = optional + *(uint16_t *)(coff + 16);
    int count = *(uint16_t *)(coff + 2);
    for (int i = 0; i < count; i++) {
        uint32_t *s = (uint32_t *)(section + 40 * i);
        memcpy(base + s[3], raw + s[5], s[4]);
    }
    uint32_t at = *(uint32_t *)(optional + 112 + 40), end = at + *(uint32_t *)(optional + 116 + 40);
    while (at < end) {
        uint32_t page = *(uint32_t *)(base + at), block = *(uint32_t *)(base + at + 4);
        for (uint32_t i = 8; i < block; i += 2) {
            uint16_t entry = *(uint16_t *)(base + at + i);
            if (entry >> 12 == 10) *(uint64_t *)(base + page + (entry & 4095)) += (uint64_t)base;
        }
        at += block;
    }
    /* Los permisos de cada sección, como un firmware que protege la memoria. */
    for (int i = 0; i < count; i++) {
        uint32_t *s = (uint32_t *)(section + 40 * i), flags = s[9];
        mprotect(base + s[3], (s[2] + 4095) & ~4095u, PROT_READ | (flags >> 31 ? PROT_WRITE : 0) | (flags >> 29 & 1 ? PROT_EXEC : 0));
    }
    return base + *(uint32_t *)(optional + 16);
}

int main(int count, char **args) {
    if (count < 6) return 2;
    setvbuf(stdout, NULL, _IOLBF, 0);
    width = atoi(args[2]);
    height = atoi(args[3]);
    screen = calloc((size_t)width * height + 1, 4);
    if (args[4][0] == '!') { fail_first = 1; args[4]++; }
    int unknown_origin = args[4][0] == '?';
    if (unknown_origin) args[4]++;
    if (args[4][0] != '-')
        for (char *part = strtok(args[4], ","); part; part = strtok(NULL, ",")) {
            char *colon;
            keys[key_count].at = strtod(part, &colon);
            keys[key_count++].code = strtoul(colon + 1, NULL, 0);
        }
    /* Como lo deja GRUB justo antes de abrir el menú. */
    memset(environment, '#', sizeof environment);
    const char *lines = "# GRUB Environment Block\ncairn_current=1\ncairn_menu=trying\ncairn_state=stable\n";
    memcpy(environment, lines, strlen(lines));
    char *rest = args[5], *disk;
    while ((disk = strsep(&rest, ","))) {
        struct Disk *d = &disks[disk_count];
        d->bus = strtol(disk, &disk, 0);
        disk++;
        for (char *file; (file = strsep(&disk, "|"));) if (*file == '@') {
            struct Part *p = &parts[part_count++];
            if (!(p->image = fopen(file + 1, "rb"))) { perror(file + 1); return 2; }
            fseeko(p->image, 0, SEEK_END);
            p->media.id = 7; p->media.present = p->media.partition = 1; p->media.block_size = 512;
            p->media.last = ftello(p->image) / 512 - 1;
            p->blocks.media = &p->media;
            p->blocks.read = read_blocks;
            memcpy(p->path, (uint8_t[]){3, d->bus, 6, 0, disk_count, 0, 4, 1, 6, 0, part_count + 1, 0, 0x7f, 0xff, 4, 0}, 16);
        } else if (*file) strcpy(d->files[d->count++], file);
        memcpy(d->path, (uint8_t[]){3, d->bus, 6, 0, disk_count, 0, 4, 1, 6, 0, 0, 0, 0x7f, 0xff, 4, 0}, 16);
        volumes[disk_count].revision = 1;
        volumes[disk_count].open = open_volume;
        volumes[disk_count++].disk = d;
    }
    if (count > 6) folder = args[6];
    for (int i = 7; i < count; i++) shots[shot_count++] = atof(args[i]);
    mode_info[1] = width;
    mode_info[2] = height;
    mode.info = mode_info;
    graphics.blt = blt;
    graphics.mode = &mode;
    static void *input[3], *output[16], *services[48], *system[16];
    input[1] = read_key;
    for (int i = 0; i < 16; i++) output[i] = nothing;
    for (int i = 0; i < 48; i++) services[i] = nothing;
    services[3 + 5] = allocate;
    services[3 + 6] = release;
    services[3 + 16] = protocol;
    services[3 + 22] = load;
    services[3 + 23] = start;
    services[3 + 24] = leave;
    services[3 + 28] = stall;
    services[3 + 36] = handles;
    services[3 + 37] = locate;
    system[6] = input;
    system[8] = output;
    static void *runtime[16];
    runtime[3 + 6] = variable;
    system[11] = runtime;
    system[12] = services;
    self_image.device = unknown_origin ? NULL : &disks[0];
    EFI Status (*entry)(void *, void *) = place(args[1]);
    unsigned long status = entry(&self_image, system);
    summary();
    printf("vuelve con %#lx\n", status);
    return 0;
}
