# Experiencia cotidiana sin terminal

Este documento describe los servicios locales de ajustes (`cairn-settingsd`), la integración con el escritorio (`cairn-shell`), el plan de portales (`xdg-desktop-portal`) y cómo verificar las tareas cotidianas sin abrir una terminal (`sh` y `zsh` siguen disponibles de forma opcional).

## Servicio de ajustes (`crates/cairn-settingsd`)

`cairn-settingsd` centraliza las operaciones del sistema que necesita la interfaz gráfica detrás de una API local versionada (`v1`) sobre socket Unix (`/run/cairn/settingsd.sock`), con backends Linux reales detrás de traits y mocks deterministas para pruebas en macOS:

| Subsistema | Backend Linux (`#[cfg(target_os = "linux")]`) | Capacidad requerida |
| --- | --- | --- |
| **Red** | `/sys/class/net/*` + `rfkill` / netlink | `network-manage` (`netdev`) |
| **Audio** | PipeWire + WirePlumber (`wpctl`) | `audio-control` (`audio` o `seat`) |
| **Bluetooth** | BlueZ sobre D-Bus del sistema (`org.bluez`) | `bluetooth-manage` (`bluetooth`) |
| **Energía** | `/sys/class/power_supply/*`, `platform_profile`, `/sys/power/state` | `power-suspend` (`power` o `seat`) / `power-shutdown` (`power`) |
| **Almacenamiento** | `/sys/block/*`, `/proc/mounts`, montaje por `UUID=` | `storage-mount` (`storage`) |

### Modelo de autorización sin `root`

La sesión de escritorio se ejecuta como un usuario sin privilegios (`uid >= 1000`) perteneciente a los grupos `seat`, `audio`, `netdev`, `bluetooth`, `power` y `storage`. `AuthPolicy` comprueba explícitamente cada capacidad antes de invocar un backend:

- Un usuario restringido (p. ej. solo en `seat`) puede leer estado y ajustar volumen, pero recibe `err forbidden` al intentar cambiar Wi-Fi, Bluetooth, apagar o montar volúmenes.
- Los volúmenes del sistema no extraíbles (p. ej. raíz `/`) se rechazan explícitamente en `storage.unmount`.

## Integración en `crates/cairn-shell`

`cairn-shell` conecta la interfaz con `cairn-settingsd` y el sistema de archivos local respetando los tokens de `cairn-theme`:

- **Panel de ajustes (`settings_panel.rs`)**: cliente `SettingsClient` sobre socket Unix para red, audio, Bluetooth, energía y volúmenes.
- **Bandeja (`tray.rs`)**: popovers de Monitor (`270 px`), Sincronización (`270 px`) y Reproducción/Temporizador (`290 px`), radio `22 px`.
- **Portapapeles (`clipboard.rs`)**: historial de `372 px` con búsqueda, fijado persistente, orden fijados-primero y vaciado selectivo que conserva entradas fijadas.
- **Bienvenida (`welcome.rs`)**: recorrido completo de los 8 pasos del asistente con transición de `220 ms` respetando `reduced-motion`.
- **Gestor de archivos mínimo (`files.rs`)**: listado real de directorios, creación de carpetas, navegación arriba/abajo y borrado de entradas sobre rutas locales o puntos de montaje `/run/media/cairn/<id>`.
- **Notificaciones (`notifications.rs`)**: banners de `364 px` con TTL de `5.5 s`, pausa en hover, descarte por arrastre (`offset_x > 80` o `velocity_x > 500`) e historial.

## Plan e integración de portales (`xdg-desktop-portal`)

Para soportar aplicaciones Wayland modernas y sandboxing sin acoplar el escritorio a GTK ni KDE, CairnOS integra **`xdg-desktop-portal` upstream** sobre el bus de sesión D-Bus junto a un backend ligero propio **`xdg-desktop-portal-cairn`** (escrito en Rust dentro del workspace en el siguiente incremento Linux):

| Portal D-Bus | Integración en CairnOS |
| --- | --- |
| `org.freedesktop.impl.portal.Settings` | Lee tema claro/oscuro, acento y `reduced-motion` desde `cairn-theme` / `cairn-settingsd` |
| `org.freedesktop.impl.portal.FileChooser` | Abre el selector de `cairn-shell` (`files.rs`) y devuelve descriptores de archivo al cliente |
| `org.freedesktop.impl.portal.Notification` | Reenvía avisos a `NotificationCenter` de `cairn-shell` |
| `org.freedesktop.impl.portal.ScreenCast` / `Screenshot` | Negocia flujos PipeWire con `cairn-compositor` con consentimiento explícito del usuario |

Configuración prevista en `/usr/share/xdg-desktop-portal/cairn-portals.conf`:

```ini
[preferred]
default=cairn
```

Los paquetes de soporte (`expat`, `dbus`, `json-c`, `lua`, `alsa-lib`, `pipewire`, `wireplumber`, `bluez`, `xdg-desktop-portal`) están versionados con doble hash SHA-256/SHA-512 en `config/desktop-sources.json` y `docs/desktop/sources.lock.json` (`python3 scripts/build_desktop.py sources`), listos para empaquetarse con `pacman` en el repositorio propio firmado.

## Cómo probar las tareas cotidianas sin terminal

### 1. Validación automatizada portable (macOS o Linux)

```sh
# Verificar compilación y pruebas de servicios, autorización, IPC y escritorio
cargo check -p cairn-settingsd -p cairn-shell -p cairn-theme -p cairn-compositor
cargo test -p cairn-settingsd -p cairn-shell -p cairn-theme -p cairn-compositor

# Verificar fuentes upstream de D-Bus, PipeWire, WirePlumber, BlueZ y xdg-desktop-portal
python3 scripts/build_desktop.py sources
```

Las pruebas verifican sobre un socket Unix real que un usuario de escritorio sin `root` puede:
- consultar y modificar volumen/silencio, Wi-Fi, Bluetooth y perfil de energía;
- montar y desmontar un volumen extraíble por UUID (impidiendo desmontar la raíz);
- navegar, crear y eliminar carpetas reales desde `FileManager`;
- filtrar, fijar y vaciar el historial del portapapeles;
- recorrer los 8 pasos del asistente de bienvenida;
- recibir, pausar y descartar notificaciones respetando `reduced-motion`.

### 2. Validación interactiva en sesión Linux (hardware real o banco de pruebas)

1. Iniciar sesión como usuario normal (en grupos `seat,audio,netdev,bluetooth,power,storage`) con `dbus-daemon`, `pipewire`, `wireplumber`, `bluetoothd`, `cairn-settingsd` y `cairn-compositor`.
2. Completar el asistente de bienvenida seleccionando tema, acento y red Wi-Fi.
3. Desde el panel de ajustes y la bandeja, ajustar el volumen, alternar Bluetooth, cambiar el perfil de energía y montar una unidad USB extraíble.
4. Abrir **Archivos**, crear una carpeta en la unidad montada, copiar texto entre aplicaciones verificando el panel **Portapapeles** y comprobar la llegada de notificaciones en la esquina superior derecha.
5. Confirmar que todas las tareas anteriores se completan desde la interfaz gráfica sin necesidad de abrir la terminal (`sh`/`zsh` permanecen accesibles como aplicación opcional).
