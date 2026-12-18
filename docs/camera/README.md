# Cámara

El kernel ya maneja las webcams USB con `uvcvideo` (en el portátil de pruebas,
`1bcf:2b98 Integrated_Webcam_HD` → `/dev/video0` y `/dev/video1`, `root:video 0660`).

## Acceso

- Las cuentas de personas están en el grupo `video`: en la imagen (`scripts/root_image.py`)
  y, en equipos ya instalados, con `camera_access` en `cairn-desktop.install` al actualizar.
  El grupo se aplica al volver a iniciar sesión.
- Las apps de Flathub con `devices=all` (Brave, Chrome, Slack, VS Code…) abren
  `/dev/video*` directamente.

## Pendiente

- PipeWire se compila con `-Dv4l2=disabled`: no hay nodos de cámara y el portal de
  cámara (apps que no tienen `devices=all`, como Firefox en modo estricto) no ve ninguna.
  Habilitarlo requiere recompilar PipeWire y repartir `usr/lib/spa-0.2/v4l2/` en un
  paquete, como hace `cairn-bluetooth` con `bluez5`.
