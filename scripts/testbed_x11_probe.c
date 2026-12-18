/* Cliente X11 mínimo para el banco de pruebas de la capa X11.
 *
 * Se conecta a $DISPLAY, pregunta por la extensión GLX (versión y cuántas
 * configuraciones de color ofrece la pantalla: sin GLX, los juegos X11 no
 * dibujan con la GPU), abre una ventana de color y la deja unos segundos para
 * la captura. Escribe una línea JSON por resultado. Solo usa libxcb y
 * libxcb-glx, que ya están en el sistema. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <xcb/xcb.h>
#include <xcb/glx.h>

int main(int argc, char **argv) {
    int seconds = argc > 1 ? atoi(argv[1]) : 8;
    int screen_number = 0;
    xcb_connection_t *c = xcb_connect(NULL, &screen_number);
    if (xcb_connection_has_error(c)) {
        printf("{\"connected\":false}\n");
        return 1;
    }
    const xcb_setup_t *setup = xcb_get_setup(c);
    printf("{\"connected\":true,\"vendor\":\"%.*s\"}\n",
           xcb_setup_vendor_length(setup), xcb_setup_vendor(setup));

    /* Pedir una extensión que el servidor no tiene cierra la conexión. */
    const xcb_query_extension_reply_t *glx = xcb_get_extension_data(c, &xcb_glx_id);
    xcb_glx_query_version_reply_t *version = glx && glx->present
        ? xcb_glx_query_version_reply(c, xcb_glx_query_version(c, 1, 4), NULL) : NULL;
    if (version) {
        xcb_glx_get_fb_configs_reply_t *configs =
            xcb_glx_get_fb_configs_reply(c, xcb_glx_get_fb_configs(c, screen_number), NULL);
        printf("{\"glx\":\"%u.%u\",\"fb_configs\":%u}\n", version->major_version,
               version->minor_version, configs ? configs->num_FB_configs : 0);
        free(configs);
        free(version);
    } else {
        printf("{\"glx\":null}\n");
    }

    xcb_screen_iterator_t it = xcb_setup_roots_iterator(setup);
    for (int i = 0; i < screen_number; i++)
        xcb_screen_next(&it);
    xcb_screen_t *screen = it.data;
    xcb_window_t window = xcb_generate_id(c);
    uint32_t values[] = {0x5b8df5, XCB_EVENT_MASK_EXPOSURE};
    xcb_create_window(c, XCB_COPY_FROM_PARENT, window, screen->root, 0, 0, 420, 260, 0,
                      XCB_WINDOW_CLASS_INPUT_OUTPUT, screen->root_visual,
                      XCB_CW_BACK_PIXEL | XCB_CW_EVENT_MASK, values);
    const char *title = "Prueba X11 de CairnOS";
    xcb_change_property(c, XCB_PROP_MODE_REPLACE, window, XCB_ATOM_WM_NAME, XCB_ATOM_STRING, 8,
                        strlen(title), title);
    xcb_map_window(c, window);
    xcb_flush(c);
    printf("{\"window\":%u}\n", window);
    fflush(stdout);
    sleep(seconds);
    xcb_disconnect(c);
    return 0;
}
