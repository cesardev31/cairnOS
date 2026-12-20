# Consumo del portátil con batería

Medición real en CairnOS, kernel 7.3.8-cairn, el 20 de diciembre de 2026,
20:51:49–20:54:49 UTC. Diecinueve muestras separadas por diez segundos,
durante 180 segundos. Cargador desconectado y batería descargando en todas.
No se modificaron ajustes ni se impuso una carga de trabajo: sesión habitual
con el agente y el muestreador activos. Brillo y carga del sistema por muestra
en `samples.jsonl`.

| Medida | Resultado |
| --- | --- |
| Consumo medio (corriente × tensión) | 10,91 W |
| Mediana | 10,08 W |
| Mínimo / máximo muestreados | 7,84 / 15,13 W |
| Consumo estimado por caída de carga y tensión media | 10,71 W |
| Capacidad completa / de diseño | 1,899 / 3,684 Ah |
| Capacidad conservada | 51,55 % |
| Autonomía restante estimada al finalizar | 37 minutos |

El controlador informa del 51,55 % conservado, no del 40 % estimado por el
usuario. La autonomía es una extrapolación con la carga restante y el consumo
medio; no es una descarga completa medida. La estimación por caída de carga
usa tensión media, no un contador de energía integrado. Son datos del firmware,
no de un vatímetro externo; una ventana corta no caracteriza todo el uso diario.
No hay prueba equivalente de CachyOS y estos datos no demuestran una ventaja
comparativa ni que la batería dure el doble.

Repetición desde la raíz del repositorio (sobrescribe estos resultados):

```sh
python3 docs/energy/battery/measure.py > docs/energy/battery/measurement.log
```

`measure.py` conserva la captura exacta usada; es una herramienta de evidencia,
no un componente del sistema. Solo lee sysfs y procfs. Omite el número de serie.
`measurement.log` contiene las lecturas y el resumen; `samples.jsonl` las
muestras originales; `result.json` los cálculos y límites. Se verificaron 19
muestras JSON válidas, cargador desconectado y descarga continua.
