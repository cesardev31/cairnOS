# Traer al frente la ventana de otro programa (xdg-activation)

El compositor ofrece `xdg_activation_v1`. Al abrir un enlace desde una app, el
navegador pide el foco con un permiso; el compositor lo acepta si el permiso
tiene menos de 10 segundos, restaura la ventana si estaba minimizada, cambia al
escritorio donde está y le da el foco (`restore_window`). Los permisos viejos se
ignoran para no robar el foco a destiempo.

Prueba: `wayland::activation_tests::solo_permisos_recientes` (33 pruebas del
compositor, todas correctas, con `cargo test -p cairn-compositor --all-features --lib`).
