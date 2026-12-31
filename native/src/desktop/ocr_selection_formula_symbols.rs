//! Translate only marks present in the selected text. In particular, an OCR
//! digit next to a variable is not evidence that the digit was a power.
pub(super) fn script(c: char) -> Option<(char, char)> {
    let (marker, value) = match c {
        '⁰' => ('^', '0'),
        '¹' => ('^', '1'),
        '²' => ('^', '2'),
        '³' => ('^', '3'),
        '⁴'..='⁹' => ('^', char::from(b'4' + (c as u32 - '⁴' as u32) as u8)),
        '₀'..='₉' => ('_', char::from(b'0' + (c as u32 - '₀' as u32) as u8)),
        '⁺' => ('^', '+'),
        '⁻' => ('^', '-'),
        '⁼' => ('^', '='),
        '⁽' => ('^', '('),
        '⁾' => ('^', ')'),
        'ⁱ' => ('^', 'i'),
        'ⁿ' => ('^', 'n'),
        '₊' => ('_', '+'),
        '₋' => ('_', '-'),
        '₌' => ('_', '='),
        '₍' => ('_', '('),
        '₎' => ('_', ')'),
        'ᵢ' => ('_', 'i'),
        'ⱼ' => ('_', 'j'),
        'ₐ'..='ₓ' => ('_', *b"aeox".get((c as u32 - 'ₐ' as u32) as usize)? as char),
        'ₕ'..='ₜ' => (
            '_',
            *b"hklmnpst".get((c as u32 - 'ₕ' as u32) as usize)? as char,
        ),
        _ => return None,
    };
    Some((marker, value))
}

pub(super) fn symbol(c: char) -> Option<&'static str> {
    Some(match c {
        'α' => "alpha",
        'β' => "beta",
        'γ' => "gamma",
        'δ' => "delta",
        'ε' => "varepsilon",
        'ζ' => "zeta",
        'η' => "eta",
        'θ' => "theta",
        'ι' => "iota",
        'κ' => "kappa",
        'λ' => "lambda",
        'μ' => "mu",
        'ν' => "nu",
        'ξ' => "xi",
        'π' => "pi",
        'ρ' => "rho",
        'σ' => "sigma",
        'τ' => "tau",
        'υ' => "upsilon",
        'φ' => "varphi",
        'χ' => "chi",
        'ψ' => "psi",
        'ω' => "omega",
        'Γ' => "Gamma",
        'Δ' => "Delta",
        'Θ' => "Theta",
        'Λ' => "Lambda",
        'Ξ' => "Xi",
        'Π' => "Pi",
        'Σ' => "Sigma",
        'Υ' => "Upsilon",
        'Φ' => "Phi",
        'Ψ' => "Psi",
        'Ω' => "Omega",
        '±' => "pm",
        '∓' => "mp",
        '×' => "times",
        '÷' => "div",
        '⋅' | '·' => "cdot",
        '≠' => "neq",
        '≥' => "geq",
        '≤' => "leq",
        '≈' => "approx",
        '≡' => "equiv",
        '√' => "sqrt",
        '∞' => "infty",
        '∑' => "sum",
        '∏' => "prod",
        '∫' => "int",
        '∬' => "iint",
        '∮' => "oint",
        '∂' => "partial",
        '∇' => "nabla",
        '∈' => "in",
        '∉' => "notin",
        '∀' => "forall",
        '∃' => "exists",
        '∪' => "cup",
        '∩' => "cap",
        '⊂' => "subset",
        '⊆' => "subseteq",
        '→' => "to",
        '⇒' => "Rightarrow",
        '⇔' => "Leftrightarrow",
        _ => return None,
    })
}

pub(super) fn normalize(text: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut groups = Vec::new();
    while let Some(c) = chars.next() {
        // Bound nesting and the total cost of enclosing scripted groups below.
        if groups.len() > 64 {
            return None;
        }
        if let Some((marker, digit)) = script(c) {
            if out.trim_end().is_empty() {
                return None;
            }
            out.push(marker);
            out.push('{');
            out.push(digit);
            while let Some((kind, digit)) = chars.peek().copied().and_then(script) {
                if marker != kind {
                    break;
                }
                out.push(digit);
                chars.next();
            }
            out.push('}');
        } else if let Some(command) = symbol(c) {
            out.push('\\');
            out.push_str(command);
            if c == '√' && chars.next_if_eq(&'(').is_some() {
                groups.push((')', '}', out.len()));
                out.push('{');
            } else if chars.peek().is_some_and(char::is_ascii_alphabetic) {
                out.push(' ');
            }
        } else if matches!(c, ')' | ']' | '}') {
            let (end, output, open) = groups.pop()?;
            if c != end {
                return None;
            }
            out.push(output);
            // Without a TeX group, Word's MathML script base would be only
            // the closing fence, rather than the complete parenthesized term.
            if output != '}'
                && chars.peek().copied().and_then(script).is_some()
                && !out[..open].ends_with(r"\left")
            {
                out.insert(open, '{');
                out.push('}');
            }
        } else {
            out.push(match c {
                '＝' => '=',
                '－' | '−' => '-',
                '＋' => '+',
                '／' | '∕' => '/',
                '(' | '[' | '{' => {
                    let end = match c {
                        '(' => ')',
                        '[' => ']',
                        _ => '}',
                    };
                    groups.push((end, end, out.len()));
                    c
                }
                _ => c,
            });
        }
    }
    groups.is_empty().then_some(out)
}
