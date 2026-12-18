//! The calculator's maths: reads an expression as typed (with × ÷ − and
//! friends, or * / - from the keyboard) and works it out.
//!
//! Precedence, highest first: postfix ! and %, ^ (right to left), unary minus,
//! × ÷ (and multiplying by juxtaposition: 2π, 3(4), (1)(2)), + −. Functions:
//! sin cos tan asin acos atan (degrees or radians), ln log √/sqrt, abs.
//! Constants π/pi and e; `ans` is the last answer. Brackets left open at the
//! end are closed for you.
//!
//! Numbers are f64; answers are shown to 12 significant figures, which hides
//! binary rounding (0.1 + 0.2 shows 0.3).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Angle {
    Degrees,
    Radians,
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Num(f64),
    Name(String),
    Op(char),
    Open,
    Close,
}

fn tokens(text: &str) -> Result<Vec<Token>, String> {
    let mut out = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            ' ' | '\u{2009}' | ',' => i += 1,
            '0'..='9' | '.' => {
                let start = i;
                while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                    i += 1;
                }
                // An exponent: 1.5e3, 2e-4 (not "2e" alone, which is 2 × e).
                if i + 1 < chars.len() && chars[i] == 'E' {
                    let mut j = i + 1;
                    if chars[j] == '-' || chars[j] == '+' {
                        j += 1;
                    }
                    if j < chars.len() && chars[j].is_ascii_digit() {
                        while j < chars.len() && chars[j].is_ascii_digit() {
                            j += 1;
                        }
                        i = j;
                    }
                }
                let s: String = chars[start..i].iter().collect();
                let n: f64 = s.parse().map_err(|_| "That number doesn't look right".to_string())?;
                out.push(Token::Num(n));
            }
            'π' => {
                out.push(Token::Name("pi".into()));
                i += 1;
            }
            '√' => {
                out.push(Token::Name("sqrt".into()));
                i += 1;
            }
            c if c.is_alphabetic() => {
                let start = i;
                while i < chars.len() && chars[i].is_ascii_alphabetic() {
                    i += 1;
                }
                if i == start {
                    return Err(format!("Unknown symbol {c}"));
                }
                let word: String = chars[start..i].iter().collect::<String>().to_lowercase();
                // "2e" and "eπ" read as products; split runs of known names.
                out.extend(split_names(&word)?.into_iter().map(Token::Name));
            }
            '(' | '[' => {
                out.push(Token::Open);
                i += 1;
            }
            ')' | ']' => {
                out.push(Token::Close);
                i += 1;
            }
            '+' => push_op(&mut out, '+', &mut i),
            '-' | '−' | '–' => push_op(&mut out, '-', &mut i),
            '*' | '×' | '·' => push_op(&mut out, '*', &mut i),
            '/' | '÷' => push_op(&mut out, '/', &mut i),
            '^' => push_op(&mut out, '^', &mut i),
            '%' => push_op(&mut out, '%', &mut i),
            '!' => push_op(&mut out, '!', &mut i),
            '²' => {
                out.push(Token::Op('^'));
                out.push(Token::Num(2.0));
                i += 1;
            }
            other => return Err(format!("Unknown symbol {other}")),
        }
    }
    Ok(out)
}

fn push_op(out: &mut Vec<Token>, op: char, i: &mut usize) {
    out.push(Token::Op(op));
    *i += 1;
}

const NAMES: [&str; 13] = ["asin", "acos", "atan", "sqrt", "sin", "cos", "tan", "abs", "ans", "log", "ln", "pi", "e"];

/// "epi" → ["e", "pi"]; longest known name first.
fn split_names(word: &str) -> Result<Vec<String>, String> {
    let mut rest = word;
    let mut out = Vec::new();
    while !rest.is_empty() {
        let name = NAMES.iter().filter(|n| rest.starts_with(*n)).max_by_key(|n| n.len()).ok_or_else(|| format!("Unknown word {word}"))?;
        out.push(name.to_string());
        rest = &rest[name.len()..];
    }
    Ok(out)
}

struct Parser<'a> {
    toks: &'a [Token],
    pos: usize,
    angle: Angle,
    ans: f64,
}

pub fn evaluate(text: &str, angle: Angle, ans: f64) -> Result<f64, String> {
    let mut toks = tokens(text)?;
    if toks.is_empty() {
        return Err(String::new());
    }
    // Close brackets left open.
    let open = toks.iter().filter(|t| **t == Token::Open).count() as i64 - toks.iter().filter(|t| **t == Token::Close).count() as i64;
    for _ in 0..open.max(0) {
        toks.push(Token::Close);
    }
    let mut p = Parser { toks: &toks, pos: 0, angle, ans };
    let v = p.sum()?;
    if p.pos != toks.len() {
        return Err("Something's missing".into());
    }
    if v.is_nan() {
        return Err("Not a number".into());
    }
    if v.is_infinite() {
        return Err("Too large".into());
    }
    // 15 significant figures, so binary leftovers don't follow the answer
    // into the next sum (sin 30 is 0.5, not 0.49999999999999994).
    Ok(format!("{v:.14e}").parse().unwrap_or(v))
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Token> {
        self.toks.get(self.pos)
    }

    fn sum(&mut self) -> Result<f64, String> {
        let mut v = self.product()?;
        while let Some(Token::Op(c @ ('+' | '-'))) = self.peek().cloned() {
            self.pos += 1;
            let r = self.product()?;
            v = if c == '+' { v + r } else { v - r };
        }
        Ok(v)
    }

    fn product(&mut self) -> Result<f64, String> {
        let mut v = self.unary()?;
        loop {
            match self.peek().cloned() {
                Some(Token::Op(c @ ('*' | '/'))) => {
                    self.pos += 1;
                    let r = self.unary()?;
                    if c == '/' {
                        if r == 0.0 {
                            return Err("Can't divide by zero".into());
                        }
                        v /= r;
                    } else {
                        v *= r;
                    }
                }
                // Side by side: 2π, 3(4), 2sin(30).
                Some(Token::Num(_) | Token::Name(_) | Token::Open) => v *= self.power()?,
                _ => return Ok(v),
            }
        }
    }

    fn unary(&mut self) -> Result<f64, String> {
        match self.peek() {
            Some(Token::Op('-')) => {
                self.pos += 1;
                Ok(-self.unary()?)
            }
            Some(Token::Op('+')) => {
                self.pos += 1;
                self.unary()
            }
            _ => self.power(),
        }
    }

    fn power(&mut self) -> Result<f64, String> {
        let base = self.postfix()?;
        if let Some(Token::Op('^')) = self.peek() {
            self.pos += 1;
            // Right to left, and -2 allowed: 2^-1.
            let exp = self.unary()?;
            return Ok(base.powf(exp));
        }
        Ok(base)
    }

    fn postfix(&mut self) -> Result<f64, String> {
        let mut v = self.atom()?;
        loop {
            match self.peek() {
                Some(Token::Op('!')) => {
                    self.pos += 1;
                    v = factorial(v)?;
                }
                Some(Token::Op('%')) => {
                    self.pos += 1;
                    v /= 100.0;
                }
                _ => return Ok(v),
            }
        }
    }

    fn atom(&mut self) -> Result<f64, String> {
        match self.peek().cloned() {
            Some(Token::Num(n)) => {
                self.pos += 1;
                Ok(n)
            }
            Some(Token::Open) => {
                self.pos += 1;
                let v = self.sum()?;
                match self.peek() {
                    Some(Token::Close) => {
                        self.pos += 1;
                        Ok(v)
                    }
                    _ => Err("A bracket is missing".into()),
                }
            }
            Some(Token::Name(n)) => {
                self.pos += 1;
                match n.as_str() {
                    "pi" => Ok(std::f64::consts::PI),
                    "e" => Ok(std::f64::consts::E),
                    "ans" => Ok(self.ans),
                    f => {
                        // A function takes the next power: sin 30, sin(30), √2^2 = √(2²).
                        let x = self.power()?;
                        self.function(f, x)
                    }
                }
            }
            Some(Token::Close) => Err("A bracket is missing".into()),
            _ => Err("Something's missing".into()),
        }
    }

    fn function(&self, name: &str, x: f64) -> Result<f64, String> {
        let to_rad = |v: f64| if self.angle == Angle::Degrees { v.to_radians() } else { v };
        let from_rad = |v: f64| if self.angle == Angle::Degrees { v.to_degrees() } else { v };
        let v = match name {
            "sin" => clean(to_rad(x).sin()),
            "cos" => clean(to_rad(x).cos()),
            "tan" => {
                let c = clean(to_rad(x).cos());
                if c == 0.0 {
                    return Err("Not defined there".into());
                }
                clean(to_rad(x).sin()) / c
            }
            "asin" | "acos" if !(-1.0..=1.0).contains(&x) => return Err("Not a number".into()),
            "asin" => from_rad(x.asin()),
            "acos" => from_rad(x.acos()),
            "atan" => from_rad(x.atan()),
            "ln" | "log" if x <= 0.0 => return Err("Not a number".into()),
            "ln" => x.ln(),
            "log" => x.log10(),
            "sqrt" if x < 0.0 => return Err("Not a number".into()),
            "sqrt" => x.sqrt(),
            "abs" => x.abs(),
            other => return Err(format!("Unknown word {other}")),
        };
        Ok(v)
    }
}

/// sin(180°) is 1.2e-16 in binary; treat tiny leftovers as zero.
fn clean(v: f64) -> f64 {
    if v.abs() < 1e-14 { 0.0 } else { v }
}

fn factorial(n: f64) -> Result<f64, String> {
    if n < 0.0 || n.fract() != 0.0 {
        return Err("Factorials need a whole number".into());
    }
    if n > 170.0 {
        return Err("Too large".into());
    }
    Ok((1..=n as u64).fold(1.0, |acc, k| acc * k as f64))
}

/// An answer for people: 12 significant figures, no trailing zeros, a minus
/// sign (−), and very large or small numbers as 1.5 × 10¹⁵.
pub fn format(v: f64) -> String {
    if v == 0.0 {
        return "0".into();
    }
    let sign = if v < 0.0 { "−" } else { "" };
    let a = v.abs();
    let exp = a.log10().floor() as i32;
    if !(-9..15).contains(&exp) {
        let mantissa = a / 10f64.powi(exp);
        // Rounding can carry to 10.0.
        let (mantissa, exp) = if trim(&format!("{mantissa:.11}")) == "10" { (1.0, exp + 1) } else { (mantissa, exp) };
        return format!("{sign}{} × 10{}", trim(&format!("{mantissa:.11}")), superscript(exp));
    }
    let decimals = (11 - exp).clamp(0, 20) as usize;
    let s = trim(&format!("{a:.decimals$}"));
    if s == "0" { "0".into() } else { format!("{sign}{s}") }
}

fn trim(s: &str) -> String {
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s.to_string() }
}

fn superscript(n: i32) -> String {
    n.to_string()
        .chars()
        .map(|c| match c {
            '-' => '⁻',
            '0' => '⁰',
            '1' => '¹',
            '2' => '²',
            '3' => '³',
            '4' => '⁴',
            '5' => '⁵',
            '6' => '⁶',
            '7' => '⁷',
            '8' => '⁸',
            _ => '⁹',
        })
        .collect()
}

/// The answer as plain text, for the clipboard and for typing on with:
/// 1500000000000000 rather than 1.5 × 10¹⁵, - rather than −.
pub fn plain(v: f64) -> String {
    let s = format(v);
    if let Some((m, e)) = s.split_once(" × 10") {
        let e: String = e
            .chars()
            .map(|c| match c {
                '⁻' => '-',
                '⁰' => '0',
                '¹' => '1',
                '²' => '2',
                '³' => '3',
                '⁴' => '4',
                '⁵' => '5',
                '⁶' => '6',
                '⁷' => '7',
                '⁸' => '8',
                _ => '9',
            })
            .collect();
        return format!("{}E{e}", m.replace('−', "-"));
    }
    s.replace('−', "-")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn calc(s: &str) -> String {
        match evaluate(s, Angle::Degrees, 42.0) {
            Ok(v) => format(v),
            Err(e) => e,
        }
    }

    #[test]
    fn everyday_sums() {
        assert_eq!(calc("1 + 2 × 3"), "7");
        assert_eq!(calc("(1 + 2) × 3"), "9");
        assert_eq!(calc("0.1 + 0.2"), "0.3");
        assert_eq!(calc("10 ÷ 4"), "2.5");
        assert_eq!(calc("1 ÷ 3"), "0.333333333333");
        assert_eq!(calc("2 − 5"), "−3");
        assert_eq!(calc("−3 − −3"), "0");
        assert_eq!(calc("50%"), "0.5");
        assert_eq!(calc("200 × 15%"), "30");
        assert_eq!(calc("8/2*4"), "16");
        assert_eq!(calc("1/0"), "Can't divide by zero");
        assert_eq!(calc("(2 + 3"), "5");
        assert_eq!(calc("2 +"), "Something's missing");
        assert_eq!(calc("ans + 1"), "43");
    }

    #[test]
    fn scientific() {
        assert_eq!(calc("2^10"), "1024");
        assert_eq!(calc("2^3^2"), "512");
        assert_eq!(calc("−2^2"), "−4");
        assert_eq!(calc("2^-1"), "0.5");
        assert_eq!(calc("3²"), "9");
        assert_eq!(calc("5!"), "120");
        assert_eq!(calc("sin(30)"), "0.5");
        assert_eq!(calc("sin 180"), "0");
        assert_eq!(calc("cos(60)"), "0.5");
        assert_eq!(calc("tan(90)"), "Not defined there");
        assert_eq!(calc("asin(1)"), "90");
        assert_eq!(calc("√16"), "4");
        assert_eq!(calc("√(−1)"), "Not a number");
        assert_eq!(calc("log(1000)"), "3");
        assert_eq!(calc("ln(e)"), "1");
        assert_eq!(calc("2π"), "6.28318530718");
        assert_eq!(calc("2(3 + 4)"), "14");
        assert_eq!(calc("(1 + 1)(2 + 2)"), "8");
        assert_eq!(evaluate("sin(pi/2)", Angle::Radians, 0.0).map(format), Ok("1".into()));
        assert_eq!(calc("1.5E3"), "1500");
        assert_eq!(calc("2e"), "5.43656365692");
        assert_eq!(calc("3.5!"), "Factorials need a whole number");
    }

    #[test]
    fn shows_answers_plainly() {
        assert_eq!(format(1e15), "1 × 10¹⁵");
        assert_eq!(format(-2.5e-12), "−2.5 × 10⁻¹²");
        assert_eq!(format(123456789012.0), "123456789012");
        assert_eq!(format(0.000123), "0.000123");
        assert_eq!(format(9.9999999999999e20), "1 × 10²¹");
        assert_eq!(plain(-2.5e-12), "-2.5E-12");
        assert_eq!(plain(-3.0), "-3");
        assert_eq!(calc(&plain(1.5e20)), "1.5 × 10²⁰");
    }
}
