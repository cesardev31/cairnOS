# Sonido y pantalla compartida

PipeWire mueve el sonido y el vídeo compartido. Lo arranca `cairn-session` en cada sesión, con WirePlumber (decide las conexiones) y `pipewire-pulse` (apps que hablan PulseAudio). Las apps que usan ALSA directamente, como Brave, salen también por PipeWire (`/etc/alsa/conf.d`).

- `/dev/snd` es del grupo `audio`; el instalador incluye en él a la cuenta creada.
- `cairn-login` permite pedir prioridad de tiempo real (`RLIMIT_RTPRIO`), que es lo que evita los cortes.

## Compartir pantalla

```
app ── ScreenCast ──> xdg-desktop-portal ──> xdg-desktop-portal-cairn ──> cairn-dialog (¿qué compartir?)
                                                      └──> cairn-screencast ── ext-image-copy-capture ──> compositor
app <────────────── PipeWire (solo ese nodo) ─────────────────┘
```

- `cairn-screencast` (`crates/cairn-screencast`) captura la pantalla o una ventana y la publica en PipeWire, a 30 cuadros por segundo como máximo. Con la pantalla quieta no envía nada. Termina si se cierra la ventana, la sesión o el portal.
- Nada se comparte sin elegirlo. La elección se reutiliza solo mientras la app siga abierta: los navegadores abren una sesión para la vista previa y otra para compartir.
- Mientras se comparte hay un aviso en la isla; al tocarlo se corta.
- `Screenshot` pregunta en cada captura y la guarda en Imágenes.

## Pruebas

| Orden | Qué comprueba | Resultado |
| --- | --- | --- |
| `make test-media` | Servicios, tiempo real, un tono de 440 Hz grabado a la salida de la tarjeta, y pantalla y ventana recibidas por el portal | `media.json`, `pantalla-recibido.png`, `ventana-recibido.png` |
| `make test-browser-portals` | Brave real: suena, elige un archivo, comparte la pantalla, pregunta una vez y se detiene desde la isla | `browser.json`, `navegador-*.png` |

## Límites

- Probado en la máquina de prueba, sin GPU: falta medir la fluidez y el sonido en el equipo real. Algunos portátiles necesitan además firmware de sonido (SOF) y los perfiles UCM de ALSA, que aún no se incluyen.
- La captura pasa por memoria (`wl_shm`), no por `dmabuf`.
- Sin Bluetooth ni cámara.
- Brave no se identifica al compartir, así que el diálogo no puede decir su nombre.
- Los protocolos de captura están abiertos a cualquier programa sin aislar. Para las apps aisladas hay que filtrarlos en el compositor (`security-context-v1`) antes de instalar ninguna.
