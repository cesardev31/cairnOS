"""Inyección XTest dirigida a la ventana anidada; restaura foco y puntero."""
import ctypes as C
import time


def exercise():
    x = C.CDLL('libX11.so.6')
    xt = C.CDLL('libXtst.so.6')
    display = C.c_void_p
    window = C.c_ulong
    x.XOpenDisplay.argtypes = [C.c_char_p]
    x.XOpenDisplay.restype = display
    x.XDefaultRootWindow.argtypes = [display]
    x.XDefaultRootWindow.restype = window
    x.XQueryTree.argtypes = [display, window, C.POINTER(window), C.POINTER(window), C.POINTER(C.POINTER(window)), C.POINTER(C.c_uint)]
    x.XFetchName.argtypes = [display, window, C.POINTER(C.c_char_p)]
    x.XFree.argtypes = [C.c_void_p]
    x.XGetInputFocus.argtypes = [display, C.POINTER(window), C.POINTER(C.c_int)]
    x.XSetInputFocus.argtypes = [display, window, C.c_int, C.c_ulong]
    x.XTranslateCoordinates.argtypes = [display, window, window, C.c_int, C.c_int, C.POINTER(C.c_int), C.POINTER(C.c_int), C.POINTER(window)]
    x.XQueryPointer.argtypes = [display, window, C.POINTER(window), C.POINTER(window), C.POINTER(C.c_int), C.POINTER(C.c_int), C.POINTER(C.c_int), C.POINTER(C.c_int), C.POINTER(C.c_uint)]
    x.XWarpPointer.argtypes = [display, window, window, C.c_int, C.c_int, C.c_uint, C.c_uint, C.c_int, C.c_int]
    x.XStringToKeysym.argtypes = [C.c_char_p]
    x.XStringToKeysym.restype = C.c_ulong
    x.XKeysymToKeycode.argtypes = [display, C.c_ulong]
    x.XKeysymToKeycode.restype = C.c_uint
    x.XSync.argtypes = [display, C.c_int]
    x.XCloseDisplay.argtypes = [display]
    xt.XTestFakeKeyEvent.argtypes = [display, C.c_uint, C.c_int, C.c_ulong]
    xt.XTestFakeButtonEvent.argtypes = [display, C.c_uint, C.c_int, C.c_ulong]
    d = x.XOpenDisplay(None)
    if not d:
        raise RuntimeError('XTest requiere DISPLAY accesible')
    root = x.XDefaultRootWindow(d)

    def find(parent):
        name = C.c_char_p()
        if x.XFetchName(d, parent, C.byref(name)) and name.value:
            match = name.value == b'CairnOS compositor'
            x.XFree(name)
            if match:
                return parent
        r, p, children, count = window(), window(), C.POINTER(window)(), C.c_uint()
        if not x.XQueryTree(d, parent, C.byref(r), C.byref(p), C.byref(children), C.byref(count)):
            return None
        try:
            for i in range(count.value):
                result = find(children[i])
                if result:
                    return result
        finally:
            if children:
                x.XFree(children)
        return None

    target = find(root)
    if not target:
        x.XCloseDisplay(d)
        raise RuntimeError('No se encontró la ventana del compositor anidado')
    old_focus, revert = window(), C.c_int()
    x.XGetInputFocus(d, C.byref(old_focus), C.byref(revert))
    r, child, rx, ry, wx, wy, mask = window(), window(), C.c_int(), C.c_int(), C.c_int(), C.c_int(), C.c_uint()
    x.XQueryPointer(d, root, C.byref(r), C.byref(child), C.byref(rx), C.byref(ry), C.byref(wx), C.byref(wy), C.byref(mask))
    try:
        x.XSetInputFocus(d, target, 1, 0)
        # La primera ventana del espacio se coloca en (72,64).
        x.XWarpPointer(d, 0, target, 0, 0, 0, 0, 140, 160)
        for down in (1, 0):
            xt.XTestFakeButtonEvent(d, 1, down, 0)
        code = x.XKeysymToKeycode(d, x.XStringToKeysym(b'a'))
        for down in (1, 0):
            xt.XTestFakeKeyEvent(d, code, down, 0)
        x.XSync(d, 0)
        time.sleep(.5)
    finally:
        x.XWarpPointer(d, 0, root, 0, 0, 0, 0, rx.value, ry.value)
        x.XSetInputFocus(d, old_focus, revert, 0)
        x.XSync(d, 0)
        x.XCloseDisplay(d)
