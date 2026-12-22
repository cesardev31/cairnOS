//! Cálculos de la Calculadora y del buscador.
//!
//! Entiende `+ - * / ^`, sus formas tipográficas (`× ÷ −`), paréntesis,
//! porcentajes al estilo de una calculadora de bolsillo (`200 + 10 %` = 220),
//! factorial, `√`/`sqrt`, `ln`, `log`, `sin`/`cos`/`tan` en grados y las
//! constantes `pi`/`π` y `e`. La coma y el punto valen los dos como decimal.

/// Resultado de evaluar una expresión completa; `None` si no se entiende o no
/// tiene valor (división entre cero, raíz de un negativo…).
pub fn eval(input: &str) -> Option<f64> {
    let tokens = lex(input)?;
    let mut p = Parser { tokens: &tokens, at: 0 };
    let value = p.expr()?.0;
    (p.at == tokens.len() && value.is_finite()).then_some(value)
}

/// Respuesta del buscador: solo si lo escrito es una cuenta y no un número
/// suelto o una palabra.
pub fn answer(input: &str) -> Option<String> {
    let tokens = lex(input)?;
    let operation = tokens.iter().any(|t| matches!(t, Tok::Op(_) | Tok::Func(_) | Tok::Percent | Tok::Bang));
    let digit = input.chars().any(|c| c.is_ascii_digit());
    if !operation || !digit {
        return None;
    }
    eval(input).map(format)
}

/// Número para enseñar: doce cifras significativas, sin ceros de sobra ni
/// el ruido de la coma flotante (`0.1 + 0.2` da `0,3`).
pub fn format(value: f64) -> String {
    if value == 0.0 {
        return "0".into();
    }
    let rounded: f64 = format!("{value:.11e}").parse().unwrap_or(value);
    let magnitude = rounded.abs();
    let text = if !(1e-9..1e15).contains(&magnitude) {
        let s = format!("{rounded:.8e}");
        let (mantissa, exp) = s.split_once('e').unwrap_or((&s, "0"));
        // «E» y no «e», que es la constante: así el resultado se puede seguir usando.
        format!("{}E{exp}", trim(mantissa))
    } else {
        let decimals = (11 - magnitude.log10().floor() as i32).clamp(0, 20) as usize;
        trim(&format!("{rounded:.decimals$}")).to_owned()
    };
    text.replace('.', decimal())
}

/// Separador decimal del idioma del escritorio.
pub fn decimal() -> &'static str {
    if crate::i18n::language().id == "en" { "." } else { "," }
}

fn trim(s: &str) -> &str {
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.') } else { s }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Tok {
    Num(f64),
    /// π o e: se pueden multiplicar sin signo (`2π`).
    Const(f64),
    Op(char),
    Open,
    Close,
    Percent,
    Bang,
    Func(Func),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Func {
    Sqrt,
    Ln,
    Log,
    Sin,
    Cos,
    Tan,
}

fn lex(input: &str) -> Option<Vec<Tok>> {
    let chars: Vec<char> = input.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            ' ' | '\t' | '\u{a0}' | '\u{202f}' => i += 1,
            '0'..='9' | '.' | ',' => {
                let start = i;
                while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.' || chars[i] == ',') {
                    i += 1;
                }
                let text: String = chars[start..i].iter().map(|&c| if c == ',' { '.' } else { c }).collect();
                if text.matches('.').count() > 1 || text == "." {
                    return None;
                }
                // Notación científica: `2E-13`, como la escribe `format`, o `2e13`.
                // `2e-1` sigue siendo «dos por e, menos uno».
                let mut exponent = String::new();
                if let Some(mark @ ('e' | 'E')) = chars.get(i) {
                    let sign = usize::from(*mark == 'E' && matches!(chars.get(i + 1), Some('+' | '-' | '−')));
                    let digits: String = chars[i + 1 + sign..].iter().take_while(|c| c.is_ascii_digit()).collect();
                    if !digits.is_empty() {
                        let minus = sign == 1 && chars[i + 1] != '+';
                        i += 1 + sign + digits.len();
                        exponent = format!("e{}{digits}", if minus { "-" } else { "" });
                    }
                }
                out.push(Tok::Num((text + &exponent).parse().ok().filter(|n: &f64| n.is_finite())?));
            }
            '*' | '×' | '·' => single(&mut out, &mut i, Tok::Op('*')),
            'x' if is_times(&chars, i) => single(&mut out, &mut i, Tok::Op('*')),
            '+' => single(&mut out, &mut i, Tok::Op('+')),
            '-' | '−' | '–' => single(&mut out, &mut i, Tok::Op('-')),
            '/' | '÷' | ':' => single(&mut out, &mut i, Tok::Op('/')),
            '^' => single(&mut out, &mut i, Tok::Op('^')),
            '(' => single(&mut out, &mut i, Tok::Open),
            ')' => single(&mut out, &mut i, Tok::Close),
            '%' => single(&mut out, &mut i, Tok::Percent),
            '!' => single(&mut out, &mut i, Tok::Bang),
            '√' => single(&mut out, &mut i, Tok::Func(Func::Sqrt)),
            'π' => single(&mut out, &mut i, Tok::Const(std::f64::consts::PI)),
            c if c.is_alphabetic() => {
                let start = i;
                while i < chars.len() && chars[i].is_alphabetic() {
                    i += 1;
                }
                let word: String = chars[start..i].iter().collect::<String>().to_lowercase();
                out.push(match word.as_str() {
                    "pi" => Tok::Const(std::f64::consts::PI),
                    "e" => Tok::Const(std::f64::consts::E),
                    "sqrt" | "raiz" | "raíz" => Tok::Func(Func::Sqrt),
                    "ln" => Tok::Func(Func::Ln),
                    "log" => Tok::Func(Func::Log),
                    "sin" | "sen" => Tok::Func(Func::Sin),
                    "cos" => Tok::Func(Func::Cos),
                    "tan" => Tok::Func(Func::Tan),
                    _ => return None,
                });
            }
            _ => return None,
        }
    }
    Some(out)
}

fn single(out: &mut Vec<Tok>, i: &mut usize, tok: Tok) {
    out.push(tok);
    *i += 1;
}

/// Una `x` entre números (`3x4`) es un por; en otra parte es una palabra.
fn is_times(chars: &[char], i: usize) -> bool {
    let before = chars[..i].iter().rev().find(|c| !c.is_whitespace());
    let after = chars[i + 1..].iter().find(|c| !c.is_whitespace());
    before.is_some_and(|c| c.is_ascii_digit() || *c == ')') && after.is_some_and(|c| c.is_ascii_digit() || *c == '(')
}

struct Parser<'a> {
    tokens: &'a [Tok],
    at: usize,
}

/// Valor y si acaba en `%` (para `a + b %`).
type Value = (f64, bool);

impl Parser<'_> {
    fn peek(&self) -> Option<Tok> {
        self.tokens.get(self.at).copied()
    }

    fn expr(&mut self) -> Option<Value> {
        let (mut value, mut percent) = self.term()?;
        while let Some(Tok::Op(op @ ('+' | '-'))) = self.peek() {
            self.at += 1;
            let (rhs, rhs_percent) = self.term()?;
            // 200 + 10 % = 220, como en una calculadora de bolsillo.
            let rhs = if rhs_percent { value * rhs } else { rhs };
            value = if op == '+' { value + rhs } else { value - rhs };
            percent = false;
        }
        Some((value, percent))
    }

    fn term(&mut self) -> Option<Value> {
        let (mut value, mut percent) = self.unary()?;
        loop {
            let op = match self.peek() {
                Some(Tok::Op(op @ ('*' | '/'))) => {
                    self.at += 1;
                    op
                }
                // Multiplicación implícita: 2(3+1), 2π, 3√4.
                Some(Tok::Open | Tok::Func(_) | Tok::Const(_)) => '*',
                Some(Tok::Num(_)) if matches!(self.tokens.get(self.at.wrapping_sub(1)), Some(Tok::Close)) => '*',
                _ => break,
            };
            let (rhs, _) = self.unary()?;
            value = if op == '*' { value * rhs } else if rhs == 0.0 { return None } else { value / rhs };
            percent = false;
        }
        Some((value, percent))
    }

    fn unary(&mut self) -> Option<Value> {
        match self.peek() {
            Some(Tok::Op('-')) => {
                self.at += 1;
                self.unary().map(|(v, p)| (-v, p))
            }
            Some(Tok::Op('+')) => {
                self.at += 1;
                self.unary()
            }
            _ => self.power(),
        }
    }

    fn power(&mut self) -> Option<Value> {
        let base = self.postfix()?;
        if self.peek() == Some(Tok::Op('^')) {
            self.at += 1;
            let (exp, _) = self.unary()?;
            return Some((base.0.powf(exp), false));
        }
        Some(base)
    }

    fn postfix(&mut self) -> Option<Value> {
        let (mut value, mut percent) = (self.primary()?, false);
        loop {
            match self.peek() {
                Some(Tok::Percent) => {
                    value /= 100.0;
                    percent = true;
                }
                Some(Tok::Bang) => {
                    if value < 0.0 || value.fract() != 0.0 || value > 170.0 {
                        return None;
                    }
                    value = (1..=value as u64).map(|n| n as f64).product();
                    percent = false;
                }
                _ => break,
            }
            self.at += 1;
        }
        Some((value, percent))
    }

    fn primary(&mut self) -> Option<f64> {
        let tok = self.peek()?;
        self.at += 1;
        match tok {
            Tok::Num(n) | Tok::Const(n) => Some(n),
            Tok::Open => {
                let (value, _) = self.expr()?;
                // Se perdona el último paréntesis sin cerrar: «2*(3+4».
                if self.peek() == Some(Tok::Close) {
                    self.at += 1;
                } else if self.at < self.tokens.len() {
                    return None;
                }
                Some(value)
            }
            Tok::Func(f) => {
                // Con paréntesis, lo que sigue se aplica al resultado: sin(30)^2 = 0,25.
                let x = if self.peek() == Some(Tok::Open) { self.primary()? } else { self.power()?.0 };
                let rad = x.to_radians();
                let y = match f {
                    Func::Sqrt if x >= 0.0 => x.sqrt(),
                    Func::Ln if x > 0.0 => x.ln(),
                    Func::Log if x > 0.0 => x.log10(),
                    Func::Sin => rad.sin(),
                    Func::Cos => rad.cos(),
                    Func::Tan if (x / 90.0).fract() != 0.0 || (x / 90.0) as i64 % 2 == 0 => rad.tan(),
                    _ => return None,
                };
                // sin 180 da 1e-16: se deja en cero.
                Some(if y.abs() < 1e-12 { 0.0 } else { y })
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn es(input: &str) -> Option<String> {
        let _lock = crate::i18n::test_lock();
        crate::i18n::set("es");
        eval(input).map(format)
    }

    #[test]
    fn operaciones_basicas_con_precedencia() {
        assert_eq!(es("2+2"), Some("4".into()));
        assert_eq!(es("2 + 3 × 4"), Some("14".into()));
        assert_eq!(es("(2+3)*4"), Some("20".into()));
        assert_eq!(es("10 ÷ 4"), Some("2,5".into()));
        assert_eq!(es("7 − 10"), Some("-3".into()));
        assert_eq!(es("2^10"), Some("1024".into()));
        assert_eq!(es("-2^2"), Some("-4".into()));
        assert_eq!(es("3x4"), Some("12".into()));
        assert_eq!(es("2(3+1)"), Some("8".into()));
    }

    #[test]
    fn decimales_con_coma_o_punto_y_sin_ruido() {
        assert_eq!(es("0.1+0.2"), Some("0,3".into()));
        assert_eq!(es("1,5*2"), Some("3".into()));
        assert_eq!(es("1/3"), Some("0,333333333333".into()));
        assert_eq!(es("1.2.3"), None);
    }

    #[test]
    fn porcentajes_funciones_y_constantes() {
        assert_eq!(es("200 + 10%"), Some("220".into()));
        assert_eq!(es("200 - 25%"), Some("150".into()));
        assert_eq!(es("50% * 80"), Some("40".into()));
        assert_eq!(es("√16"), Some("4".into()));
        assert_eq!(es("sqrt(2)^2"), Some("2".into()));
        assert_eq!(es("5!"), Some("120".into()));
        assert_eq!(es("sin 30"), Some("0,5".into()));
        assert_eq!(es("cos 90"), Some("0".into()));
        assert_eq!(es("2π"), es("2*pi"));
        assert_eq!(es("log 1000"), Some("3".into()));
        assert_eq!(es("2*(3+4"), Some("14".into()));
    }

    #[test]
    fn errores_y_numeros_grandes() {
        assert_eq!(es("1/0"), None);
        assert_eq!(es("√-4"), None);
        assert_eq!(es("2+"), None);
        assert_eq!(es("tan 90"), None);
        assert_eq!(es("10^20"), Some("1E20".into()));
        assert_eq!(es("1/10^12"), Some("1E-12".into()));
    }

    #[test]
    fn la_notacion_cientifica_se_vuelve_a_leer() {
        for value in [1e20, 1.5e-13, -2.25e18] {
            let text = { let _lock = crate::i18n::test_lock(); crate::i18n::set("es"); format(value) };
            assert_eq!(eval(&text), Some(value), "{text}");
        }
        assert_eq!(es("1E15+1E15"), Some("2E15".into()));
        assert_eq!(es("2e3"), Some("2000".into()));
        assert_eq!(es("2e-1"), es("2*e-1"));
        assert_eq!(es("1E999"), None);
    }

    #[test]
    fn el_exponente_se_aplica_al_resultado_de_la_funcion() {
        assert_eq!(es("sin(30)^2"), Some("0,25".into()));
        assert_eq!(es("ln(e)^2*3"), Some("3".into()));
        assert_eq!(es("sqrt(9)!"), Some("6".into()));
        assert_eq!(es("√16"), Some("4".into()));
    }

    #[test]
    fn el_buscador_solo_responde_a_cuentas() {
        let _lock = crate::i18n::test_lock();
        crate::i18n::set("es");
        assert_eq!(answer("12*3"), Some("36".into()));
        assert_eq!(answer("√2").is_some(), true);
        assert_eq!(answer("42"), None);
        assert_eq!(answer("firefox"), None);
        assert_eq!(answer("pi"), None);
        assert_eq!(answer("excel"), None);
        crate::i18n::set("en");
        assert_eq!(answer("10/4"), Some("2.5".into()));
        crate::i18n::set("es");
    }
}
