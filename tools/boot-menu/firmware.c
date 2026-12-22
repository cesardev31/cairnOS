/* Puente entre el menú, escrito en Tarn, y el firmware UEFI.
 *
 * UEFI llama con la convención de Microsoft y entrega tablas de punteros; Tarn
 * habla la de System V con números y punteros. Aquí solo está esa traducción:
 * qué se dibuja, qué sistemas hay y cuál arranca lo decide Tarn.
 */
#include <stddef.h>
#include <stdbool.h>
#include <stdint.h>

#define EFI __attribute__((ms_abi))
typedef uint64_t Status;
typedef void *Handle;
typedef uint16_t Char16;
typedef struct { uint32_t a; uint16_t b, c; uint8_t d[8]; } Guid;

typedef struct { uint16_t scan; Char16 character; } Key;
typedef struct Input { void *reset; Status (EFI *read)(struct Input *, Key *); void *event; } Input;
typedef struct Output {
    void *reset, *print, *test, *query, *mode, *attribute;
    Status (EFI *clear)(struct Output *);
    void *position;
    Status (EFI *cursor)(struct Output *, uint8_t);
} Output;

typedef struct {
    uint8_t header[24];
    void *before_pool[5];
    Status (EFI *allocate)(uint32_t, uint64_t, void **);
    Status (EFI *release)(void *);
    void *before_handle[9];
    Status (EFI *protocol)(Handle, const Guid *, void **);
    void *before_load[5];
    Status (EFI *load)(uint8_t, Handle, void *, void *, uint64_t, Handle *);
    Status (EFI *start)(Handle, uint64_t *, Char16 **);
    void *exit;
    Status (EFI *unload)(Handle);
    void *before_stall[2];
    Status (EFI *stall)(uint64_t);
    Status (EFI *watchdog)(uint64_t, uint64_t, uint64_t, Char16 *);
    Status (EFI *connect)(Handle, Handle *, void *, uint8_t);
    void *before_handles[5];
    Status (EFI *handles)(uint32_t, const Guid *, void *, uint64_t *, Handle **);
    Status (EFI *locate)(const Guid *, void *, void **);
} Services;
_Static_assert(offsetof(Services, load) == 24 + 22 * 8, "LoadImage");
_Static_assert(offsetof(Services, stall) == 24 + 28 * 8, "Stall");
_Static_assert(offsetof(Services, handles) == 24 + 36 * 8, "LocateHandleBuffer");

typedef struct {
    uint8_t header[24];
    void *vendor;
    uint64_t revision;
    Handle input_handle;
    Input *input;
    Handle output_handle;
    Output *output;
    Handle error_handle;
    void *error, *runtime;
    Services *services;
} System;
_Static_assert(offsetof(System, services) == 96, "BootServices");

typedef struct { uint32_t version, width, height; } ModeInfo;
typedef struct { uint32_t count, current; ModeInfo *info; } Mode;
typedef struct Graphics {
    void *query, *set;
    Status (EFI *blt)(struct Graphics *, uint32_t *, uint32_t, uint64_t, uint64_t, uint64_t, uint64_t, uint64_t,
                      uint64_t, uint64_t);
    Mode *mode;
} Graphics;

typedef struct File {
    uint64_t revision;
    Status (EFI *open)(struct File *, struct File **, const Char16 *, uint64_t, uint64_t);
    Status (EFI *close)(struct File *);
    void *remove;
    Status (EFI *read)(struct File *, uint64_t *, void *);
    Status (EFI *write)(struct File *, uint64_t *, const void *);
    void *position;
    Status (EFI *seek)(struct File *, uint64_t);
} File;
typedef struct Volume { uint64_t revision; Status (EFI *open)(struct Volume *, File **); } Volume;
typedef struct { uint32_t revision; Handle parent; System *system; Handle device; } LoadedImage;
typedef struct { uint8_t type, subtype, length[2]; } DevicePath;

static const Guid GRAPHICS = {0x9042a9de, 0x23dc, 0x4a38, {0x96, 0xfb, 0x7a, 0xde, 0xd0, 0x80, 0x51, 0x6a}};
static const Guid VOLUME = {0x964e5b22, 0x6459, 0x11d2, {0x8e, 0x39, 0x00, 0xa0, 0xc9, 0x69, 0x72, 0x3b}};
static const Guid IMAGE = {0x5b1b31a1, 0x9562, 0x11d2, {0x8e, 0x3f, 0x00, 0xa0, 0xc9, 0x69, 0x72, 0x3b}};
static const Guid PATH = {0x09576e91, 0x6d3f, 0x11d2, {0x8e, 0x39, 0x00, 0xa0, 0xc9, 0x69, 0x72, 0x3b}};

enum { MAX_VOLUMES = 32, MAX_PATH_UNITS = 200, LOADER_DATA = 2, BUFFER_TO_VIDEO = 2, READ = 1, READ_WRITE = 3, STATE_LENGTH = 6 };

static System *firmware;
static Services *services;
static Handle self;
static Graphics *graphics;
static Handle volumes[MAX_VOLUMES];
static uint32_t volume_count;
static uint64_t ticks_per_ms, first_tick;

void tarn_main(void);
int32_t firmware_start(uint32_t volume, const uint8_t *path, uint64_t length);
extern const uint8_t menu_font[];

static uint64_t ticks(void) {
    uint32_t low, high;
    __asm__ volatile("lfence; rdtsc" : "=a"(low), "=d"(high));
    return (uint64_t)high << 32 | low;
}

/* El compilador puede generar llamadas a estas dos. */
void *memcpy(void *to, const void *from, size_t count) {
    void *result = to;
    __asm__ volatile("rep movsb" : "+D"(to), "+S"(from), "+c"(count) : : "memory");
    return result;
}
void *memset(void *to, int value, size_t count) {
    void *result = to;
    __asm__ volatile("rep stosb" : "+D"(to), "+c"(count) : "a"(value) : "memory");
    return result;
}

uint32_t firmware_width(void) { return graphics->mode->info->width; }
uint32_t firmware_height(void) { return graphics->mode->info->height; }
const uint8_t *firmware_font(void) { return menu_font; }
void firmware_wait(uint32_t microseconds) { services->stall(microseconds); }
double firmware_seconds(void) { return (double)(ticks() - first_tick) / (double)ticks_per_ms / 1000.0; }
void firmware_copy(uint32_t *to, const uint32_t *from, uint64_t pixels) { memcpy(to, from, pixels * 4); }

uint8_t *firmware_memory(uint64_t bytes) {
    void *memory = NULL;
    return services->allocate(LOADER_DATA, bytes, &memory) ? NULL : memory;
}

void firmware_show(uint32_t *pixels, uint32_t x, uint32_t y, uint32_t width, uint32_t height) {
    graphics->blt(graphics, pixels, BUFFER_TO_VIDEO, x, y, x, y, width, height, (uint64_t)firmware_width() * 4);
}

/* Código de exploración en los 16 bits altos y carácter en los bajos; 0 si no hay tecla. */
uint32_t firmware_key(void) {
    Key key;
    if (firmware->input->read(firmware->input, &key)) return 0;
    return (uint32_t)key.scan << 16 | key.character;
}

uint32_t firmware_volumes(void) { return volume_count; }

/* Las rutas llegan en ASCII desde Tarn, o en los nombres que dio firmware_directory. */
static int wide(Char16 *to, const uint8_t *path, uint64_t length) {
    if (length >= MAX_PATH_UNITS) return 0;
    for (uint64_t i = 0; i < length; i++) to[i] = path[i];
    to[length] = 0;
    return 1;
}

static File *open_file(uint32_t volume, const uint8_t *path, uint64_t length, uint64_t mode) {
    Char16 name[MAX_PATH_UNITS];
    Volume *system;
    File *root, *file = NULL;
    if (volume >= volume_count || !wide(name, path, length)) return NULL;
    if (services->protocol(volumes[volume], &VOLUME, (void **)&system) || system->open(system, &root)) return NULL;
    if (root->open(root, &file, name, mode, 0)) file = NULL;
    root->close(root);
    return file;
}

bool firmware_exists(uint32_t volume, const uint8_t *path, uint64_t length) {
    File *file = open_file(volume, path, length, READ);
    if (file) file->close(file);
    return file != NULL;
}

/* Nombre de la carpeta `index` dentro de `path`. Devuelve su longitud, 0 si no hay
 * más y 1 con "." para lo que no interesa (archivos y nombres que no son ASCII). */
uint32_t firmware_directory(uint32_t volume, const uint8_t *path, uint64_t length, uint32_t index, uint8_t *name,
                            uint32_t capacity) {
    union { uint64_t align; uint8_t bytes[1024]; } info;
    File *directory = open_file(volume, path, length, READ);
    uint32_t result = 0;
    if (!directory) return 0;
    for (uint32_t i = 0; i <= index; i++) {
        uint64_t size = sizeof info;
        if (directory->read(directory, &size, &info) || size < 82) goto done;
    }
    const Char16 *found = (const Char16 *)(info.bytes + 80);
    if (!(*(uint64_t *)(info.bytes + 72) & 0x10)) goto skip;
    for (; found[result]; result++) {
        if (result >= capacity || found[result] < 32 || found[result] > 126) goto skip;
        name[result] = (uint8_t)found[result];
    }
    goto done;
skip:
    name[0] = '.';
    result = 1;
done:
    directory->close(directory);
    return result;
}

static DevicePath *next_node(DevicePath *node) {
    return (DevicePath *)((uint8_t *)node + (node->length[0] | node->length[1] << 8));
}

/* Subtipo del bus del disco (0x17 NVMe, 0x12 SATA, 0x05 USB…) o 0. */
uint32_t firmware_bus(uint32_t volume) {
    DevicePath *node;
    uint32_t bus = 0;
    if (volume >= volume_count || services->protocol(volumes[volume], &PATH, (void **)&node)) return 0;
    for (; node->type != 0x7f; node = next_node(node))
        if (node->type == 3) bus = node->subtype;
    return bus;
}

/* Carga y ejecuta un programa EFI de un volumen. Solo vuelve si falló o terminó. */
int32_t firmware_start(uint32_t volume, const uint8_t *path, uint64_t length) {
    DevicePath *device, *node;
    uint8_t *full;
    Handle image = NULL;
    if (volume >= volume_count || length >= MAX_PATH_UNITS) return 1;
    if (services->protocol(volumes[volume], &PATH, (void **)&device)) return 1;
    for (node = device; node->type != 0x7f; node = next_node(node)) {}
    uint64_t prefix = (uint64_t)((uint8_t *)node - (uint8_t *)device), file = 4 + (length + 1) * 2;
    if (services->allocate(LOADER_DATA, prefix + file + 4, (void **)&full)) return 1;
    memcpy(full, device, prefix);
    full[prefix] = 4;     /* medio */
    full[prefix + 1] = 4; /* archivo */
    full[prefix + 2] = (uint8_t)file;
    full[prefix + 3] = (uint8_t)(file >> 8);
    for (uint64_t i = 0; i <= length; i++) {
        full[prefix + 4 + i * 2] = i < length ? path[i] : 0;
        full[prefix + 5 + i * 2] = 0;
    }
    memcpy(full + prefix + file, (const uint8_t[]){0x7f, 0xff, 4, 0}, 4);
    Status status = services->load(0, self, full, NULL, 0, &image);
    services->release(full);
    if (status) {
        /* Con arranque seguro la imagen puede quedar cargada sin permiso. */
        if (image) services->unload(image);
        return 2;
    }
    services->watchdog(300, 0, 0, NULL);
    services->start(image, NULL, NULL);
    services->watchdog(0, 0, 0, NULL);
    return 3;
}


/* Anota en el entorno de GRUB cómo va el menú: `cairn_menu` pasa a valer `state`,
 * de seis letras como lo que había (ver config/boot/cairn.cfg.in). Se reescribe en
 * su sitio, sin cambiar el tamaño del archivo. Es lo único que el menú escribe. */
void firmware_state(const uint8_t *state) {
    static const char path[] = "\\EFI\\BOOT\\grubenv", name[] = "\ncairn_menu=";
    uint8_t text[1024];
    uint64_t size = sizeof text, at = 0, match;
    File *file = open_file(0, (const uint8_t *)path, sizeof path - 1, READ_WRITE);
    if (!file) return;
    if (!file->read(file, &size, text) && size == sizeof text)
        for (; at + sizeof name - 1 + STATE_LENGTH < size; at++) {
            for (match = 0; match < sizeof name - 1 && text[at + match] == (uint8_t)name[match]; match++) {}
            if (match < sizeof name - 1 || text[at + match + STATE_LENGTH] != '\n') continue;
            memcpy(text + at + match, state, STATE_LENGTH);
            if (!file->seek(file, 0)) file->write(file, &size, text);
            break;
        }
    file->close(file);
}

/* CairnOS arranca siempre, aunque el menú no pueda dibujarse o tenga un fallo. */
static void start_cairn(const char *state) {
    static const char loader[] = "\\EFI\\BOOT\\BOOTX64.EFI";
    firmware_state((const uint8_t *)state);
    firmware_start(0, (const uint8_t *)loader, sizeof loader - 1);
}

_Noreturn void tarn_rt_fault(void) {
    start_cairn("failed");
    for (;;) services->stall(1000000);
}

/* Tarn libera sus textos con esta función. El menú solo usa literales, que no se
 * reservan: no hay nada que devolver. */
void tarn_free(void *memory) { (void)memory; }

static bool has(uint32_t volume, const char *path) {
    uint64_t length = 0;
    while (path[length]) length++;
    return firmware_exists(volume, (const uint8_t *)path, length);
}

/* Deja en `volumes` los discos, con la ESP de CairnOS en el 0. Sin ella queda vacía:
 * arrancar otro disco en su lugar sería peor que no enseñar el menú. */
static void find_volumes(void) {
    LoadedImage *image;
    Handle *found, own = NULL;
    uint64_t count;
    /* Con el arranque rápido el firmware solo prepara el disco del que arranca. */
    if (!services->handles(0, NULL, NULL, &count, &found)) {
        for (uint64_t i = 0; i < count; i++) services->connect(found[i], NULL, NULL, 1);
        services->release(found);
    }
    /* Quien abrió el menú puede no decir de qué disco salió, o decir otro. */
    if (!services->protocol(self, &IMAGE, (void **)&image)) own = image->device;
    if (own) volumes[volume_count++] = own;
    if (!services->handles(2, &VOLUME, NULL, &count, &found)) {
        for (uint64_t i = 0; i < count && volume_count < MAX_VOLUMES; i++)
            if (found[i] != own) volumes[volume_count++] = found[i];
        services->release(found);
    }
    for (uint32_t i = 0; i < volume_count; i++) {
        if (!has(i, "\\EFI\\BOOT\\cairn.cfg") || !has(i, "\\EFI\\cairn\\menu.efi")) continue;
        own = volumes[i];
        volumes[i] = volumes[0];
        volumes[0] = own;
        return;
    }
    volume_count = 0;
}

EFI Status efi_main(Handle image, System *system) {
    self = image;
    firmware = system;
    services = system->services;
    services->watchdog(0, 0, 0, NULL);
    first_tick = ticks();
    services->stall(10000);
    ticks_per_ms = (ticks() - first_tick) / 10;
    find_volumes();
    if (volume_count && ticks_per_ms && !services->locate(&GRAPHICS, NULL, (void **)&graphics)) {
        if (system->output) system->output->cursor(system->output, 0);
        first_tick = ticks();
        tarn_main();
    }
    start_cairn("chosen");
    /* Con un error GRUB sigue de largo y arranca CairnOS. */
    return 0x8000000000000000ull | 14;
}
