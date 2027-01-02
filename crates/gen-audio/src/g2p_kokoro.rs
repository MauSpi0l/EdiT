//! G2P español propio de EdiT para Kokoro: texto -> fonemas IPA
//! del vocabulario Kokoro, sin espeak-ng (GPL) ni phonemizer.
//!
//! Reglas grafema->fonema del español con seseo latinoamericano
//! (doctrina de [`crate::voz::g2p_es`]: c/z -> s), yeísmo
//! (ll/y -> ʝ), aproximantes β/ð/ɣ intervocálicas, vibrante
//! simple ɾ vs múltiple r, diptongos con j/w, acento léxico ˈ
//! (tilde escrita o regla general: penúltima si termina en
//! vocal/n/s, última en caso contrario) y números a palabras.
//! Con acento peninsular pedido, c/z -> θ y ll -> ʎ, como el
//! espeak `es` con el que se entrenó ef_dora.
//!
//! No es un G2P general: nombres extranjeros y excepciones
//! (México, whisky) se aproximan por regla y eso se declara en
//! el recibo (`g2p: edit-g2p-es`). Para otros idiomas el puente
//! sigue usando espeak-ng como herramienta separada declarada,
//! nunca empaquetada por EdiT.

/// Fonemas que el vocabulario Kokoro conoce y este G2P emite.
pub const FONEMAS_G2P_ES: &str = "aeiouβðɣxɲʝʧɾrsθkɡŋmnl fptdbjwˈ.,;:!?ɪ";

const SIN_ACENTO: &[&str] = &[
    "el", "la", "los", "las", "de", "del", "a", "al", "en", "con", "sin", "por", "para", "que",
    "y", "o", "e", "u", "su", "tu", "mi", "se", "lo", "le", "me", "te", "nos",
    "es", // «es» átono en frase; espeak lo acentúa, la diferencia es prosódica menor
];

fn es_vocal(c: char) -> bool {
    matches!(
        c,
        'a' | 'e' | 'i' | 'o' | 'u' | 'á' | 'é' | 'í' | 'ó' | 'ú' | 'ü'
    )
}
fn vocal_base(c: char) -> char {
    match c {
        'á' => 'a',
        'é' => 'e',
        'í' => 'i',
        'ó' => 'o',
        'ú' | 'ü' => 'u',
        otro => otro,
    }
}
fn lleva_tilde(c: char) -> bool {
    matches!(c, 'á' | 'é' | 'í' | 'ó' | 'ú')
}

/// Número (0..=999_999) a palabras en español.
fn numero_a_palabras(n: u64) -> String {
    const U: &[&str] = &[
        "cero",
        "uno",
        "dos",
        "tres",
        "cuatro",
        "cinco",
        "seis",
        "siete",
        "ocho",
        "nueve",
        "diez",
        "once",
        "doce",
        "trece",
        "catorce",
        "quince",
        "dieciséis",
        "diecisiete",
        "dieciocho",
        "diecinueve",
        "veinte",
    ];
    const D: &[&str] = &[
        "",
        "",
        "veinti",
        "treinta",
        "cuarenta",
        "cincuenta",
        "sesenta",
        "setenta",
        "ochenta",
        "noventa",
    ];
    const C: &[&str] = &[
        "",
        "ciento",
        "doscientos",
        "trescientos",
        "cuatrocientos",
        "quinientos",
        "seiscientos",
        "setecientos",
        "ochocientos",
        "novecientos",
    ];
    fn menor_1000(n: u64, u: &[&str], d: &[&str], c: &[&str]) -> String {
        let mut partes: Vec<String> = Vec::new();
        if n >= 100 {
            if n == 100 {
                return "cien".into();
            }
            partes.push(c[(n / 100) as usize].into());
        }
        let r = n % 100;
        if r > 0 {
            if r <= 20 {
                partes.push(u[r as usize].into());
            } else if r < 30 {
                partes.push(format!("veinti{}", u[(r - 20) as usize]));
            } else {
                let dec = d[(r / 10) as usize];
                if r % 10 == 0 {
                    partes.push(dec.into());
                } else {
                    partes.push(format!("{dec} y {}", u[(r % 10) as usize]));
                }
            }
        }
        partes.join(" ")
    }
    if n == 0 {
        return "cero".into();
    }
    if n >= 1000 {
        let miles = n / 1000;
        let resto = n % 1000;
        let cabeza = if miles == 1 {
            "mil".to_string()
        } else {
            format!("{} mil", menor_1000(miles, U, D, C))
        };
        if resto == 0 {
            cabeza
        } else {
            format!("{cabeza} {}", menor_1000(resto, U, D, C))
        }
    } else {
        menor_1000(n, U, D, C)
    }
}

/// Fonemas de una palabra (sin espacios). Devuelve también el
/// índice de fonema de la vocal tónica, si la palabra se acentúa.
fn palabra_a_fonemas(palabra: &str, peninsular: bool) -> (Vec<char>, Option<usize>) {
    let cs: Vec<char> = palabra.chars().collect();
    let n = cs.len();
    let mut f: Vec<char> = Vec::new();
    // Índices en `f` de cada núcleo vocálico (para el acento).
    let mut nucleos: Vec<usize> = Vec::new();
    let mut tilde: Option<usize> = None; // índice de núcleo con tilde
    let mut i = 0usize;
    let sig = |i: usize| cs.get(i + 1).copied();
    while i < n {
        let c = cs[i];
        let s = sig(i);
        match c {
            'c' if s == Some('h') => {
                f.push('ʧ');
                i += 2;
            }
            'l' if s == Some('l') => {
                f.push(if peninsular { 'ʎ' } else { 'ʝ' });
                i += 2;
            }
            'r' if s == Some('r') => {
                f.push('r');
                i += 2;
            }
            'q' => {
                f.push('k');
                i += if s == Some('u') { 2 } else { 1 };
            }
            'g' if s == Some('ü') => {
                f.push(if f.is_empty() { 'ɡ' } else { 'ɣ' });
                f.push('w');
                i += 2;
            }
            'g' if s == Some('u') && matches!(cs.get(i + 2), Some('e' | 'i' | 'é' | 'í')) => {
                f.push(if f.is_empty() || matches!(f.last(), Some('n' | 'ŋ')) {
                    'ɡ'
                } else {
                    'ɣ'
                });
                i += 2;
            }
            'g' if matches!(s, Some('e' | 'i' | 'é' | 'í')) => {
                f.push('x');
                i += 1;
            }
            'g' => {
                // ɡ inicial/tras nasal, ɣ en el resto (juega, agua).
                if f.is_empty() || matches!(f.last(), Some('n' | 'ŋ')) {
                    f.push('ɡ');
                } else {
                    f.push('ɣ');
                }
                i += 1;
            }
            'j' => {
                f.push('x');
                i += 1;
            }
            'c' if matches!(s, Some('e' | 'i' | 'é' | 'í')) => {
                f.push(if peninsular { 'θ' } else { 's' });
                i += 1;
            }
            'c' => {
                f.push('k');
                i += 1;
            }
            'z' => {
                f.push(if peninsular { 'θ' } else { 's' });
                i += 1;
            }
            'x' => {
                if i == 0 {
                    f.push('s');
                } else {
                    f.push('k');
                    f.push('s');
                }
                i += 1;
            }
            'h' => {
                // Muda; hi+vocal suena j (hielo), hu+vocal w (hueso).
                if s == Some('i') && cs.get(i + 2).is_some_and(|v| es_vocal(*v)) {
                    f.push('j');
                    i += 2;
                } else if s == Some('u') && cs.get(i + 2).is_some_and(|v| es_vocal(*v)) {
                    f.push('w');
                    i += 2;
                } else {
                    i += 1;
                }
            }
            'b' | 'v' => {
                if f.is_empty() || matches!(f.last(), Some('m' | 'n')) {
                    f.push('b');
                } else {
                    f.push('β');
                }
                i += 1;
            }
            'd' => {
                if f.is_empty() || matches!(f.last(), Some('n' | 'l')) {
                    f.push('d');
                } else {
                    f.push('ð');
                }
                i += 1;
            }
            'r' => {
                if i == 0 || matches!(f.last(), Some('n' | 'l' | 's')) {
                    f.push('r');
                } else {
                    f.push('ɾ');
                }
                i += 1;
            }
            'ñ' => {
                f.push('ɲ');
                i += 1;
            }
            'y' => {
                if n == 1 {
                    nucleos.push(f.len());
                    f.push('i');
                } else if s.is_some_and(es_vocal) {
                    f.push('ʝ');
                } else {
                    f.push('j'); // diptongo final: muy, hay
                }
                i += 1;
            }
            'n' => {
                // Asimilación: ŋ ante k/ɡ/x, m ante b/p/m.
                match s {
                    Some('c' | 'g' | 'j' | 'q' | 'k') => f.push('ŋ'),
                    Some('b' | 'v' | 'p' | 'm') => f.push('m'),
                    _ => f.push('n'),
                }
                i += 1;
            }
            c if es_vocal(c) => {
                let base = vocal_base(c);
                // Diptongo: i/u átonas ante vocal -> j/w (historia, agua).
                if matches!(base, 'i' | 'u')
                    && !lleva_tilde(c)
                    && s.is_some_and(es_vocal)
                    && !matches!(s, Some('í' | 'ú'))
                {
                    f.push(if base == 'i' { 'j' } else { 'w' });
                    i += 1;
                    continue;
                }
                // Diptongo decreciente ei/ai/oi -> eɪ/aɪ/oɪ (veinte, hay).
                nucleos.push(f.len());
                if lleva_tilde(c) {
                    tilde = Some(nucleos.len() - 1);
                }
                f.push(base);
                if matches!(base, 'e' | 'a' | 'o') && s == Some('i') {
                    f.push('ɪ');
                    i += 2;
                } else if matches!(base, 'a' | 'e') && s == Some('u') {
                    f.push('w');
                    i += 2;
                } else {
                    i += 1;
                }
            }
            'w' => {
                f.push('w');
                i += 1;
            }
            'k' => {
                f.push('k');
                i += 1;
            }
            otro if otro.is_alphabetic() => {
                // f, l, m, p, s, t y extranjeras aproximadas.
                f.push(match otro {
                    'f' | 'l' | 'm' | 'p' | 's' | 't' => otro,
                    _ => 's',
                });
                i += 1;
            }
            _ => {
                i += 1;
            }
        }
    }
    if nucleos.is_empty() || SIN_ACENTO.contains(&palabra) {
        return (f, None);
    }
    let tonico = if let Some(t) = tilde {
        t
    } else if nucleos.len() == 1 {
        0
    } else {
        let ultima = cs[n - 1];
        if es_vocal(ultima) || ultima == 'n' || ultima == 's' {
            nucleos.len() - 2
        } else {
            nucleos.len() - 1
        }
    };
    (f, Some(nucleos[tonico]))
}

/// Texto español -> fonemas Kokoro con ˈ y puntuación conservada.
/// `peninsular`: c/z -> θ, ll -> ʎ (acento pedido en el perfil).
pub fn texto_a_fonemas_es(texto: &str, peninsular: bool) -> String {
    let mut salida = String::new();
    let mut palabra = String::new();
    let volcar = |palabra: &mut String, salida: &mut String| {
        if palabra.is_empty() {
            return;
        }
        let p = std::mem::take(palabra).to_lowercase();
        if p.chars().all(|c| c.is_ascii_digit()) {
            // Número a palabras (recursión acotada: palabras, no dígitos).
            let n: u64 = p.parse().unwrap_or(0);
            let fonemas = texto_a_fonemas_es(&numero_a_palabras(n.min(999_999)), peninsular);
            salida.push_str(&fonemas);
            return;
        }
        let (fonemas, tonica) = palabra_a_fonemas(&p, peninsular);
        // ˈ ante el ataque de la sílaba tónica: retrocede sobre
        // consonantes hasta la vocal anterior (máx. grupo de 2
        // si el segundo es ɾ/l/j/w: klˈaɾa, istˈoɾja).
        // espeak/Kokoro ponen ˈ inmediatamente ante la vocal
        // tónica (klˈaɾa, kontˈaɾ, emosjˈon), no ante el ataque.
        let inicio = tonica.unwrap_or(usize::MAX);
        for (idx, fonema) in fonemas.iter().enumerate() {
            if idx == inicio {
                salida.push('ˈ');
            }
            salida.push(*fonema);
        }
    };
    for c in texto.chars() {
        if c.is_alphabetic() || c.is_ascii_digit() {
            palabra.push(c);
        } else {
            volcar(&mut palabra, &mut salida);
            match c {
                '.' | ',' | ';' | ':' | '!' | '?' => salida.push(c),
                '…' => salida.push('.'),
                ' ' | '\t' | '\n' | '\r' => {
                    if !salida.is_empty() && !salida.ends_with(' ') {
                        salida.push(' ');
                    }
                }
                _ => {}
            }
        }
    }
    volcar(&mut palabra, &mut salida);
    salida.trim().replace(" .", ".").replace(" ,", ",")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frase_catalogo_seseo_y_acentos() {
        let f = texto_a_fonemas_es(
            "Hola. Esta es una voz clara y natural para contar tu historia con ritmo, color y emoción.",
            false,
        );
        assert_eq!(
            f,
            "ˈola. ˈesta es ˈuna bˈos klˈaɾa i natˌuɾˈal paɾa kontˈaɾ tu istˈoɾja kon rˈitmo, kolˈoɾ i emosjˈon."
                .replace('ˌ', "")
        );
    }

    #[test]
    fn reglas_duras() {
        // queso sin u, jamón x, niña ɲ, guerra ɡ, examen ks, hielo j.
        assert_eq!(texto_a_fonemas_es("queso", false), "kˈeso");
        assert_eq!(texto_a_fonemas_es("jamón", false), "xamˈon");
        assert_eq!(texto_a_fonemas_es("niña", false), "nˈiɲa");
        assert_eq!(texto_a_fonemas_es("guerra", false), "ɡˈera");
        assert_eq!(texto_a_fonemas_es("examen", false), "eksˈamen");
        assert_eq!(texto_a_fonemas_es("hielo", false), "jˈelo");
        assert_eq!(texto_a_fonemas_es("zorro", false), "sˈoro");
        assert_eq!(texto_a_fonemas_es("zorro", true), "θˈoro");
        assert_eq!(texto_a_fonemas_es("llegó", false), "ʝeɣˈo");
        assert_eq!(texto_a_fonemas_es("agua", false), "ˈaɣwa");
        assert_eq!(texto_a_fonemas_es("muy bien", false), "mˈuj bjˈen");
        assert_eq!(texto_a_fonemas_es("2027", false), "dˈos mˈil beɪntisjˈete");
        assert_eq!(texto_a_fonemas_es("¿Cómo estás?", false), "kˈomo estˈas?");
    }

    #[test]
    fn solo_fonemas_del_vocabulario() {
        let f = texto_a_fonemas_es(
            "El zorro marrón rápido salta; la cigüeña vuela sobre Guadalajara, psicología y xilófono.",
            false,
        );
        for c in f.chars() {
            assert!(
                FONEMAS_G2P_ES.contains(c),
                "fonema fuera de vocabulario: {c} en {f}"
            );
        }
    }
}
