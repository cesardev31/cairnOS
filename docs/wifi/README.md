# Wi-Fi

CairnOS se conecta a redes Wi-Fi con WPA2, WPA3 (SAE), redes abiertas y OWE.
Todo se compila desde fuentes verificadas (`config/base-sources.json`) y se
maneja desde Ajustes, el centro de control, el asistente o la terminal.

## Piezas

| Pieza | Qué hace |
| --- | --- |
| Kernel (`config/kernel-platform.fragment`) | cfg80211, mac80211, iwlwifi (DVM, MVM y MLD), carga de firmware comprimido con XZ, RFKILL, MSI/IOMMU y los controladores de cable y USB-Ethernet del equipo. |
| `linux-firmware` 20261124 | Firmware de los controladores integrados en el kernel para Intel Wi-Fi (`iwlwifi-*`, con sus `.pnvm`), gráficos Intel y AMD (`i915/`, `amdgpu/`) y Realtek de cable (`rtl_nic/`). `build_base.py` lee `modules.builtin.modinfo`, incluye las variantes dinámicas de Radeon y sigue los enlaces de `WHENCE` y comprime con XZ. Lista con sumas: `docs/base/firmware.json`. |
| `wireless-regdb` 2026.09.03 | Base reguladora firmada (`regulatory.db` y `.p7s`) que el kernel carga sin CRDA. Va también en el initramfs, junto al firmware de `i915/` y `amdgpu/`, porque se pide antes de montar la raíz. |
| `libnl` 3.12.0 y `wpa_supplicant` 2.12.2 | El cliente de las redes, con nl80211, SAE, OWE y 802.11ac/ax/be. Sin modo AP, P2P ni WPS. PIE y `BIND_NOW`. |
| `cairn-wifi` (`crates/cairn-wifi`) | Servicio del sistema (unidad `wifi` del init, con `CAP_NET_ADMIN` y `CAP_NET_RAW`). Lanza `wpa_supplicant` solo si hay adaptador y el Wi-Fi está encendido, guarda las redes en `/var/lib/cairn/wifi/networks.conf` (0600, solo root) y atiende en `/run/cairn-wifi.sock` a root y a las cuentas de personas (UID 1000–65534). |
| `dhcpcd` y `dhcpcd.hook` | Dirección y DNS por interfaz. El hook junta primero los DNS del cable y luego los del Wi-Fi en `/etc/resolv.conf` y deja en `/run/network.ready` las interfaces con red. |
| Escritorio | Ajustes → Red y Wi-Fi (interruptor, redes con señal, candado, contraseña oculta con ojo, Olvidar y Desconectar), tile Wi-Fi y «Elegir red» en el centro de control, y botón «Elegir red Wi-Fi» en el paso de conexión del asistente. |

## Comportamiento

- Una contraseña equivocada no se guarda: la red vuelve a pedirla con el aviso
  «La contraseña no es correcta». Si la red no responde en 25 s, se descarta.
- Al conectar con una red WPA2/WPA3 se ofrecen PSK y SAE a la vez con PMF
  opcional; una red solo WPA3 exige PMF.
- Las redes guardadas se conectan solas, también tras reiniciar el servicio o
  el equipo. Apagar el Wi-Fi bloquea la radio con rfkill y lo recuerda.
- Un adaptador cuyo firmware está en la raíz (no en el initramfs) se vuelve a
  probar tras montarla: `device-service.sh` reintenta los dispositivos PCI y
  USB que quedaron sin controlador.
- El init libera la memoria del initramfs (firmware incluido) al cambiar a la
  raíz del disco.

Desde la terminal:

```sh
cairn-wifi state | list | on | off | scan | disconnect
cairn-wifi connect "Mi red"     # pide la contraseña sin eco
cairn-wifi forget "Mi red"
```

## Prueba

```sh
./scripts/in_builder.sh python3 scripts/build_boot.py wifi-testbed-kernel
python3 scripts/testbed_wifi.py
```

El kernel del banco de pruebas es el del sistema más `mac80211_hwsim`
(`config/testbed-wifi.fragment`): tres radios simuladas. `build_boot.py` falla
si el kernel del sistema llevara ese módulo. En la VM, `wlan0` es el adaptador
de CairnOS y `wlan1`/`wlan2` hacen de puntos de acceso con un `wpa_supplicant`
compilado con modo AP solo para la prueba; `tests/wifi-dhcp.c` da la dirección.

`testbed.json` recoge las comprobaciones: adaptador detectado, redes listadas,
contraseña mala rechazada y no guardada, WPA2 con DHCP, DNS y ruta por
defecto, contraseñas ilegibles para la cuenta, reconexión tras matar el
servicio, WPA3-SAE, apagar y encender, olvidar, y conectar desde Ajustes con el
ratón y el teclado (capturas `ajustes-*.png`). `testbed.log` guarda las órdenes
con las claves ocultas.

## Límites

- Validado con radios simuladas. En el equipo objetivo (Intel AX201,
  `iwlwifi-QuZ-a0-hr-b0-77.ucode`) se prueba con el USB live (`docs/usb/`).
- Sin WPA-Enterprise (802.1X), portales cautivos ni redes ocultas desde la
  interfaz (sí con `cairn-wifi connect` si la red responde a sondeos).
- Solo el firmware de Intel y Realtek de cable; otros adaptadores necesitan
  añadir su controlador y su familia de firmware.
