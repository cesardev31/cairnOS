# Calculadora

`cairn-calculator` (`crates/cairn-shell/src/calculator.rs`) es la app de cálculo del sistema, con id `org.cairnos.Calculator`. Sigue el `CalcApp` del prototipo:

- una pantalla con la operación y el resultado en vivo;
- un teclado de 4 × 5;
- un historial de las últimas 20 operaciones, que se abre con el reloj o con Ctrl+H. Al pulsar una entrada, su resultado vuelve a la pantalla.

Las cuentas las resuelve `crates/cairn-shell/src/calc.rs`, el mismo motor que usa el buscador.

## Qué entiende

- Operaciones `+ − × ÷ ^` y paréntesis. Un paréntesis final que falte se da por cerrado.
- Multiplicación implícita: `2(3+1)`, `2π`.
- Porcentajes como en una calculadora de bolsillo: `200 + 10 %` da 220 y `50 % × 80` da 40.
- Factorial `5!`.
- Funciones `√` o `sqrt`, `ln` y `log`, y `sin`/`sen`, `cos` y `tan` en grados.
- Constantes `π`/`pi` y `e`.
- La coma y el punto sirven los dos como decimal. El resultado usa el separador del idioma del escritorio: punto en inglés y coma en los demás.
- Doce cifras significativas, sin el ruido de la coma flotante: `0.1 + 0.2` da `0,3`.
- La notación científica empieza en 10¹⁵ y por debajo de 10⁻⁹.
- División entre cero, raíz de un negativo o `tan 90`: «Error».

## Teclado

- Números y signos tal cual; `*` o `x` multiplican y `/` divide.
- Intro: igual.
- Retroceso: borra.
- Escape: limpia o cierra el historial.
- Ctrl+C: copia el resultado.

`cairn-calculator --eval "200+10%"` imprime el resultado. Sirve para scripts y pruebas.

## Buscador

Si lo escrito en el buscador o en la caja de apps es una cuenta, en lugar de apps sale el resultado (`= 36,5`). Intro o un clic lo copian al portapapeles y cierran el buscador. Un número suelto o una palabra (`pi`, `excel`) siguen buscando apps.

## Pruebas

- `cargo test -p cairn-shell --features wayland-layer-shell --lib calc launcher calculator`.
- `CAIRN_CALCULATOR_PREVIEW=docs/apps/calculator` guarda las vistas previas `calculator.png` y `calculator-history.png`, convertidas desde PPM.
- Resultados en `calculator.json`.
