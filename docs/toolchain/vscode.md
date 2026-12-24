# Tarn en VS Code

Repositorio correcto: https://github.com/tarn-lng/tarn, no el proyecto homónimo
de pruebas de API. Se instaló tarn-lang.tarn 0.0.1 desde editors/vscode con sus
dependencias fijadas mediante npm ci. La instalación es por cuenta y no entra
en la base de CairnOS.

VS Code usa Flatpak (com.visualstudio.code). Su directorio de extensiones es
~/.var/app/com.visualstudio.code/data/vscode/extensions. Se enlazó allí
el checkout local, siguiendo las instrucciones upstream. No mover el checkout
sin actualizar el enlace.

Se configuró tarn.serverPath en los ajustes de usuario para usar
~/.local/bin/tarn-lsp. El binario de desarrollo del checkout tenía un cargador
Nix distinto; el oficial instalado responde dentro del Flatpak. Se conserva
una copia de los ajustes anteriores en settings.before-tarn.json, fuera del
repositorio. No se cambiaron los otros ajustes.

Comprobaciones: VS Code lista tarn-lang.tarn@0.0.1; el servidor respondió a
initialize y shutdown con JSON-RPC/LSP dentro del Flatpak. Resultado en
vscode.json. No se ha comprobado visualmente una ventana del editor.
Recargar la ventana de VS Code para activar el lenguaje en archivos .tarn.
