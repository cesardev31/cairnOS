/* Convierte las fuentes del sistema en mapas de cobertura para el menú de arranque.
 *
 * Uso: font SALIDA TÍTULO.ttf TEXTO.ttf
 * El menú no lleva motor de fuentes: aquí FreeType dibuja una vez cada letra en
 * cada tamaño y escala. Formato, en enteros de 32 bits: número de letras y, por
 * cada una, estilo, escala en centésimas, código, ancho, alto, izquierda, arriba,
 * avance en 1/64 y posición de su cobertura (un byte por punto). */
#include <ft2build.h>
#include FT_FREETYPE_H
#include FT_MULTIPLE_MASTERS_H
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static const int SCALES[] = {100, 125, 150, 200, 300};
static const struct { int font, size, weight; } STYLES[] = {{0, 32, 700}, {1, 19, 650}, {1, 14, 450}};
enum { FIELDS = 9 };

static void check(int failed, const char *what) {
    if (failed) { fprintf(stderr, "font: %s\n", what); exit(1); }
}

int main(int count, char **args) {
    check(count != 4, "uso: font SALIDA TÍTULO.ttf TEXTO.ttf");
    FT_Library library;
    FT_Face faces[2];
    check(FT_Init_FreeType(&library), "FreeType");
    for (int i = 0; i < 2; i++) check(FT_New_Face(library, args[2 + i], 0, &faces[i]), args[2 + i]);
    size_t used = 0, room = 16 << 20;
    int32_t *glyphs = calloc(8192, FIELDS * sizeof *glyphs), total = 0;
    uint8_t *cover = malloc(room);
    check(!glyphs || !cover, "memoria");
    for (int style = 0; style < 3; style++) {
        FT_Face face = faces[STYLES[style].font];
        FT_MM_Var *axes;
        check(FT_Get_MM_Var(face, &axes), "ejes de la fuente");
        FT_Fixed values[8];
        for (unsigned a = 0; a < axes->num_axis && a < 8; a++) {
            values[a] = axes->axis[a].def;
            if (axes->axis[a].tag == FT_MAKE_TAG('w', 'g', 'h', 't')) values[a] = STYLES[style].weight * 65536;
            if (axes->axis[a].tag == FT_MAKE_TAG('o', 'p', 's', 'z')) values[a] = STYLES[style].size * 65536;
        }
        check(FT_Set_Var_Design_Coordinates(face, axes->num_axis, values), "peso de la fuente");
        for (unsigned s = 0; s < sizeof SCALES / sizeof *SCALES; s++) {
            check(FT_Set_Char_Size(face, 0, STYLES[style].size * SCALES[s] * 64 / 100, 72, 72), "tamaño");
            for (int code = 32; code < 256; code++) {
                if (code >= 127 && code < 161) continue;
                check(!FT_Get_Char_Index(face, code) && code < 127, "falta una letra");
                check(FT_Load_Char(face, code, FT_LOAD_RENDER | FT_LOAD_NO_HINTING), "letra");
                FT_Bitmap *map = &face->glyph->bitmap;
                int32_t row[FIELDS] = {style, SCALES[s], code, map->width, map->rows, face->glyph->bitmap_left,
                                       face->glyph->bitmap_top, face->glyph->linearHoriAdvance >> 10, used};
                memcpy(glyphs + FIELDS * total++, row, sizeof row);
                check(used + map->width * map->rows > room, "espacio");
                for (unsigned y = 0; y < map->rows; y++, used += map->width)
                    memcpy(cover + used, map->buffer + y * map->pitch, map->width);
            }
        }
    }
    FILE *out = fopen(args[1], "wb");
    check(!out, args[1]);
    fwrite(&total, 4, 1, out);
    fwrite(glyphs, FIELDS * 4, total, out);
    fwrite(cover, 1, used, out);
    check(fclose(out), args[1]);
    printf("%d letras, %zu KiB\n", total, (used + total * FIELDS * 4) >> 10);
}
