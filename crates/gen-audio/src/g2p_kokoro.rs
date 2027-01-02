//! G2P español propio de EdiT para Kokoro: texto -> fonemas IPA
//! del vocabulario Kokoro, sin espeak-ng (GPL) ni phonemizer.
//!
//! Reglas grafema->fonema del español mexicano es-MX (no
//! español peninsular): seseo (c/z -> s), yeísmo (ll/y -> ʝ),
//! ɛ -> e, t dental sin aspiración tʰ, tj diptongo mexicano
//! (tierra [tjˈerɾa], sin partir ti-e-rra), aproximantes
//! β/ð/ɣ intervocálicas, diptongos con j/w, acento léxico ˈ y
//! números a palabras. R/rr mexicana PESADA y poderosa por
//! defecto (`peso_rr=2` -> rɾ en Rosa/perro/corre/tierra; la r
//! vibrante sola dura igual que la ɾ simple en Kokoro, medido,
//! y rɾ suma ~54 ms por vibrante sin rː larga ni tʰ gringa).
//! La ɾ simple de pero/caro/por/tres nunca se toca: el
//! contraste perro/pero y carro/caro es el peso que se siente.
//! `peso_rr` abierto: 0=ɾ, 1=r, 2=rɾ, 3=rɾɾ, más toques.
//! Con acento peninsular pedido, c/z -> θ y ll -> ʎ.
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
/// Destino fonémico de la R/rr vibrante según `peso_rr`
/// (redondea; 0=ɾ simple, 1=r, 2=rɾ pesada, 3=rɾɾ...).
pub fn destino_rr(peso_rr: f64) -> String {
    let p = peso_rr.round() as i64;
    if p <= 0 {
        "ɾ".into()
    } else {
        let mut out = String::from("r");
        for _ in 1..p.min(16) {
            out.push('ɾ');
        }
        out
    }
}

fn palabra_a_fonemas(palabra: &str, peninsular: bool, peso_rr: f64) -> (Vec<char>, Option<usize>) {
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
                f.extend(destino_rr(peso_rr).chars());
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
                    f.extend(destino_rr(peso_rr).chars());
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

/// Modismos mexas con prosodia propia (fresca, sin caricatura):
/// interjecciones y muletillas reciben pausa/énfasis que el
/// fonemizador ya entiende. El contenido no se reescribe.
pub const MODISMOS_MX: &[(&str, &str)] = &[
    ("está padrísimo", "¡está padrísimo!"),
    ("esta padrisimo", "¡está padrísimo!"),
    ("qué onda", "¡qué onda!"),
    ("que onda", "¡qué onda!"),
    ("no manches", "¡no manches!"),
    ("qué chido", "¡qué chido!"),
    ("que chido", "¡qué chido!"),
    ("va que va", "va que va,"),
    ("ándale", "¡ándale!"),
    ("andale", "¡ándale!"),
    ("órale", "¡órale!"),
    ("orale", "¡órale!"),
    ("tantito", "tantito,"),
    ("ahorita", "ahorita,"),
];

/// Moldea modismos mexas en el texto (idempotente, sin
/// rechazos): «qué onda, órale» -> «¡qué onda!, ¡órale!».
pub fn moldear_mexicano(texto: &str) -> String {
    let mut t = texto.to_string();
    for (patron, reemplazo) in MODISMOS_MX {
        // Búsqueda sin distinguir mayúsculas, con borde de
        // palabra (no dentro de otra palabra: «ahoritita» no).
        // `desde` avanza tras cada hallazgo: el reemplazo
        // contiene el patrón («¡qué onda!») y sin avance el
        // bucle no terminaría ni moldearía la segunda vez.
        let mut desde = 0usize;
        loop {
            let bajo = t.to_lowercase();
            let Some(rel) = bajo[desde..].find(patron) else { break };
            let pos = desde + rel;
            let fin = pos + patron.len();
            let antes_ok = bajo[..pos]
                .chars()
                .last()
                .is_none_or(|c| !c.is_alphabetic());
            let despues_ok = bajo[fin..]
                .chars()
                .next()
                .is_none_or(|c| !c.is_alphabetic());
            // Ya moldeado («¡qué onda!», «tantito,»): se salta.
            let ya_moldeado = (reemplazo.starts_with('¡')
                && bajo[..pos].ends_with('¡')
                && bajo[fin..].starts_with('!'))
                || (reemplazo.ends_with(',') && bajo[fin..].starts_with(','));
            if !(antes_ok && despues_ok) || ya_moldeado {
                desde = fin;
                continue;
            }
            // pos/fin son índices de `bajo`; con texto es-MX las
            // minúsculas conservan bytes salvo İ y similares, que
            // no aparecen en los modismos: se verifica el corte.
            if !t.is_char_boundary(pos) || !t.is_char_boundary(fin) {
                break;
            }
            t.replace_range(pos..fin, reemplazo);
            desde = pos + reemplazo.len();
        }
    }
    let mut out = t
        .replace("¡¡", "¡")
        .replace("!!", "!")
        .replace("!,", "!")
        .replace("!.", "!")
        .replace(",.", ",")
        .replace(",,", ",");
    out = out.replace(",!", "!").replace(",?", "?");
    out
}

/// Capa fonética mexicana sobre fonemas ya producidos (paridad
/// con `corregir_mx` del catálogo externo): θ->s, ʎ/jj->ʝ,
/// ɛ->e, tʰ->t, rː/r vibrante -> destino según `peso_rr`.
/// La ɾ simple no se toca.
pub fn corregir_mx(fonemas: &str, peso_rr: f64) -> String {
    let f = fonemas
        .replace('θ', "s")
        .replace('ʎ', "ʝ")
        .replace("jj", "ʝ")
        .replace('ɛ', "e")
        .replace("tʰ", "t");
    let destino = destino_rr(peso_rr);
    let mut out = String::with_capacity(f.len());
    let mut chars = f.chars().peekable();
    while let Some(c) = chars.next() {
        if c == 'r' {
            if chars.peek() == Some(&'ː') {
                chars.next();
            }
            // r tras ɾ ya es parte de un destino aplicado.
            if out.ends_with('ɾ') {
                out.push('r');
            } else {
                out.push_str(&destino);
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Silencios dramáticos de los modos centrados dramática/
/// suspenso: … tras cada frase que no sea la última.
pub fn moldear_fonemas(fonemas: &str, silencios: bool) -> String {
    if !silencios {
        return fonemas.to_string();
    }
    let mut out = String::with_capacity(fonemas.len() + 8);
    let mut chars = fonemas.chars().peekable();
    while let Some(c) = chars.next() {
        out.push(c);
        if matches!(c, '.' | '!' | '?')
            && chars.peek() == Some(&' ')
            && chars.clone().nth(1).is_some()
        {
            out.push_str(" …");
        }
    }
    out
}

/// Texto español mexicano -> fonemas Kokoro con ˈ y puntuación
/// conservada, R/rr pesada por defecto (`peso_rr=2`).
/// `peninsular`: c/z -> θ, ll -> ʎ (acento pedido en el perfil).
pub fn texto_a_fonemas_es(texto: &str, peninsular: bool) -> String {
    texto_a_fonemas_es_peso(texto, peninsular, 2.0)
}

/// Como [`texto_a_fonemas_es`] con peso de R/rr abierto.
pub fn texto_a_fonemas_es_peso(texto: &str, peninsular: bool, peso_rr: f64) -> String {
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
            let fonemas =
                texto_a_fonemas_es_peso(&numero_a_palabras(n.min(999_999)), peninsular, peso_rr);
            salida.push_str(&fonemas);
            return;
        }
        let (fonemas, tonica) = palabra_a_fonemas(&p, peninsular, peso_rr);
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
            "ˈola. ˈesta es ˈuna bˈos klˈaɾa i natˌuɾˈal paɾa kontˈaɾ tu istˈoɾja kon rɾˈitmo, kolˈoɾ i emosjˈon."
                .replace('ˌ', "")
        );
    }

    #[test]
    fn reglas_duras() {
        // queso sin u, jamón x, niña ɲ, guerra ɡ, examen ks, hielo j.
        assert_eq!(texto_a_fonemas_es("queso", false), "kˈeso");
        assert_eq!(texto_a_fonemas_es("jamón", false), "xamˈon");
        assert_eq!(texto_a_fonemas_es("niña", false), "nˈiɲa");
        assert_eq!(texto_a_fonemas_es("guerra", false), "ɡˈerɾa");
        assert_eq!(texto_a_fonemas_es("examen", false), "eksˈamen");
        assert_eq!(texto_a_fonemas_es("hielo", false), "jˈelo");
        assert_eq!(texto_a_fonemas_es("zorro", false), "sˈorɾo");
        assert_eq!(texto_a_fonemas_es("zorro", true), "θˈorɾo");
        assert_eq!(texto_a_fonemas_es("llegó", false), "ʝeɣˈo");
        assert_eq!(texto_a_fonemas_es("agua", false), "ˈaɣwa");
        assert_eq!(texto_a_fonemas_es("muy bien", false), "mˈuj bjˈen");
        assert_eq!(texto_a_fonemas_es("2027", false), "dˈos mˈil beɪntisjˈete");
        assert_eq!(texto_a_fonemas_es("¿Cómo estás?", false), "kˈomo estˈas?");
    }

    #[test]
    fn rr_pesada_mexicana_contraste_perro_pero() {
        // Defecto peso_rr=2: rɾ pesada en vibrante, ɾ intacta en
        // simple. Frase de medición del catálogo externo.
        let f = texto_a_fonemas_es(
            "Rosa corre tras el perro por la terraza. Pero Ricardo ríe en la tierra. El carro caro, el zorro y la zorra.",
            false,
        );
        assert!(f.contains("rɾˈosa"), "{f}");
        assert!(f.contains("kˈorɾe"), "{f}");
        assert!(f.contains("pˈerɾo"), "{f}");
        assert!(f.contains("pˈeɾo"), "pero simple intacto: {f}");
        assert!(f.contains("tjˈerɾa"), "tj diptongo mexicano: {f}");
        assert!(f.contains("kˈarɾo") && f.contains("kˈaɾo"), "carro/caro: {f}");
        assert!(!f.contains('θ') && !f.contains('ʎ') && !f.contains("tʰ"), "{f}");
        // Peso abierto: 0 simple, 1 r nativa, 3 muy pesada.
        assert_eq!(texto_a_fonemas_es_peso("perro", false, 0.0), "pˈeɾo");
        assert_eq!(texto_a_fonemas_es_peso("perro", false, 1.0), "pˈero");
        assert_eq!(texto_a_fonemas_es_peso("perro", false, 2.0), "pˈerɾo");
        assert_eq!(texto_a_fonemas_es_peso("perro", false, 3.0), "pˈerɾɾo");
        assert_eq!(destino_rr(2.0), "rɾ");
        // Capa sobre fonemas (paridad corregir_mx externo).
        assert_eq!(
            corregir_mx("terˈaθa ʎˈeɣa tʰjˈera pˈero pˈeɾo", 2.0),
            "terɾˈasa ʝˈeɣa tjˈerɾa pˈerɾo pˈeɾo"
        );
    }

    #[test]
    fn modismos_mexas_prosodia_e_idempotente() {
        let t = moldear_mexicano(
            "Qué onda, órale, qué chido quedó el video. Ándale, ahorita lo revisamos tantito y va que va. No manches, está padrísimo.",
        );
        assert!(t.contains("¡qué onda!"), "{t}");
        assert!(t.contains("¡órale!"), "{t}");
        assert!(t.contains("¡qué chido!"), "{t}");
        assert!(t.contains("¡ándale!"), "{t}");
        assert!(t.contains("ahorita,"), "{t}");
        assert!(t.contains("tantito,"), "{t}");
        assert!(t.contains("va que va,"), "{t}");
        assert!(t.contains("¡no manches!"), "{t}");
        assert!(t.contains("¡está padrísimo!"), "{t}");
        assert_eq!(moldear_mexicano(&t), t, "idempotente");
        assert_eq!(moldear_mexicano("ahoritita no"), "ahoritita no");
        assert_eq!(
            moldear_mexicano("órale y órale, tantito y tantito"),
            "¡órale! y ¡órale! tantito, y tantito,"
        );
        // Y suena con R pesada al fonemizar el texto moldeado.
        let f = texto_a_fonemas_es(&t, false);
        assert!(f.contains("ˈonda"), "{f}");
        assert!(!f.contains('θ'), "{f}");
    }

    #[test]
    fn silencios_dramaticos_entre_frases() {
        assert_eq!(
            moldear_fonemas("ˈola. rɾˈie. fin.", true),
            "ˈola. … rɾˈie. … fin."
        );
        assert_eq!(moldear_fonemas("ˈola. fin.", false), "ˈola. fin.");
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
