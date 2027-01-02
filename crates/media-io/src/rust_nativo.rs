//! Lógica pura extraída de las herramientas C++ de Windows, en Rust nativo.
//!
//! Sustituye la parte comprobable en cualquier plataforma de
//! `tools/chromium-pipe/main.cpp` (quoting/comando) y
//! `tools/audio-evidence/main.cpp` (token/formato). El pegamento
//! Win32/COM/WASAPI sigue en C++ hasta certificación física en Windows:
//! Rust con la crate `windows` seguiría siendo FFI a la plataforma.

/// Quoting exacto de `quote()` en chromium-pipe, sobre unidades UTF-16.
pub fn quote_utf16(s: &[u16]) -> Vec<u16> {
    let mut out = vec![b'"' as u16];
    let mut slashes = 0usize;
    for &c in s {
        if c == b'\\' as u16 {
            slashes += 1;
            continue;
        }
        if c == b'"' as u16 {
            out.extend(std::iter::repeat_n(b'\\' as u16, slashes * 2 + 1));
        } else {
            out.extend(std::iter::repeat_n(b'\\' as u16, slashes));
        }
        slashes = 0;
        out.push(c);
    }
    out.extend(std::iter::repeat_n(b'\\' as u16, slashes * 2));
    out.push(b'"' as u16);
    out
}

fn push_str(out: &mut Vec<u16>, s: &str) {
    out.extend(s.encode_utf16());
}

/// Línea de comando exacta de chromium-pipe. `None` si un handle no cabe
/// en u32 (el C++ aborta con «pipe handle range»).
pub fn chromium_command(
    chrome: &[u16],
    profile: &[u16],
    reader: u64,
    writer: u64,
    no_sandbox: bool,
) -> Option<Vec<u16>> {
    if reader > u32::MAX as u64 || writer > u32::MAX as u64 {
        return None;
    }
    let mut cmd = quote_utf16(chrome);
    push_str(&mut cmd, " --headless=new --disable-gpu --disable-background-networking --disable-component-update --disable-sync --disable-extensions --no-first-run --no-default-browser-check --no-proxy-server --host-resolver-rules=");
    cmd.extend(quote_utf16(&"MAP * ~NOTFOUND".encode_utf16().collect::<Vec<_>>()));
    push_str(&mut cmd, &format!(" --remote-debugging-pipe --remote-debugging-io-pipes={reader},{writer} "));
    let mut dir: Vec<u16> = "--user-data-dir=".encode_utf16().collect();
    dir.extend_from_slice(profile);
    cmd.extend(quote_utf16(&dir));
    if no_sandbox {
        push_str(&mut cmd, " --no-sandbox");
    }
    push_str(&mut cmd, " about:blank");
    Some(cmd)
}

/// Token FNV-1a de audio-evidence sobre unidades UTF-16 del endpoint id.
pub fn endpoint_token(id_utf16: &[u16]) -> u64 {
    let mut token: u64 = 1469598103934665603;
    for &u in id_utf16 {
        token = (token ^ u as u64).wrapping_mul(1099511628211);
    }
    token
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleFormat {
    F32Le,
    S16Le,
}

/// Validación de formato de audio-evidence: f32 o PCM16, 1–8 canales,
/// 32–192 kHz, block_align coherente. `None` = abstención.
pub fn validate_endpoint(
    floating: bool,
    integer: bool,
    bits: u16,
    channels: u16,
    rate: u32,
    block_align: u16,
) -> Option<SampleFormat> {
    let format = if floating && bits == 32 {
        SampleFormat::F32Le
    } else if integer && bits == 16 {
        SampleFormat::S16Le
    } else {
        return None;
    };
    if !(1..=8).contains(&channels)
        || !(32_000..=192_000).contains(&rate)
        || block_align != channels * (bits / 8)
    {
        return None;
    }
    Some(format)
}

/// `format.json` exacto de audio-evidence.
pub fn format_json(rate: u32, channels: u16, format: SampleFormat, block_align: u16, token: u64) -> String {
    let name = match format {
        SampleFormat::F32Le => "f32le",
        SampleFormat::S16Le => "s16le",
    };
    format!(
        "{{\"scope\":\"WASAPI endpoint loopback not acoustic output\",\"sample_rate\":{rate},\"channels\":{channels},\"sample_format\":\"{name}\",\"block_align\":{block_align},\"endpoint_token\":\"{token:016x}\",\"qpc_units\":\"100ns\"}}\n"
    )
}

/// Duración válida de captura: 1–1800 s, parseo estricto sin parciales.
pub fn capture_seconds(s: &str) -> Option<u64> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse::<u64>().ok().filter(|v| (1..=1800).contains(v))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn u(s: &str) -> Vec<u16> { s.encode_utf16().collect() }
    fn s(v: &[u16]) -> String { String::from_utf16(v).unwrap() }

    #[test]
    fn quote_paridad_cpp() {
        assert_eq!(s(&quote_utf16(&u(""))), "\"\"");
        assert_eq!(s(&quote_utf16(&u("a b"))), "\"a b\"");
        assert_eq!(s(&quote_utf16(&u("a\"b"))), "\"a\\\"b\"");
        assert_eq!(s(&quote_utf16(&u("a\\"))), "\"a\\\\\"");
        assert_eq!(s(&quote_utf16(&u("a\\\"b"))), "\"a\\\\\\\"b\"");
        assert_eq!(s(&quote_utf16(&u("C:\\dir\\"))), "\"C:\\dir\\\\\"");
    }

    #[test]
    fn comando_chromium_exacto_y_abstencion() {
        let cmd = chromium_command(&u("chrome.exe"), &u("C:\\perfil"), 12, 34, false).unwrap();
        assert_eq!(s(&cmd), "\"chrome.exe\" --headless=new --disable-gpu --disable-background-networking --disable-component-update --disable-sync --disable-extensions --no-first-run --no-default-browser-check --no-proxy-server --host-resolver-rules=\"MAP * ~NOTFOUND\" --remote-debugging-pipe --remote-debugging-io-pipes=12,34 \"--user-data-dir=C:\\perfil\" about:blank");
        assert!(chromium_command(&u("c"), &u("p"), u32::MAX as u64 + 1, 1, false).is_none());
        let ns = chromium_command(&u("c"), &u("p"), 1, 2, true).unwrap();
        assert!(s(&ns).ends_with(" --no-sandbox about:blank"));
    }

    #[test]
    fn token_y_formato_audio() {
        // FNV-1a calculado a mano sobre UTF-16: vacío = offset basis.
        assert_eq!(endpoint_token(&[]), 1469598103934665603);
        assert_eq!(endpoint_token(&[0x41]), (1469598103934665603u64 ^ 0x41).wrapping_mul(1099511628211));
        assert_eq!(validate_endpoint(true, false, 32, 2, 48000, 8), Some(SampleFormat::F32Le));
        assert_eq!(validate_endpoint(false, true, 16, 1, 44100, 2), Some(SampleFormat::S16Le));
        assert_eq!(validate_endpoint(true, false, 16, 2, 48000, 4), None);
        assert_eq!(validate_endpoint(true, false, 32, 9, 48000, 36), None);
        assert_eq!(validate_endpoint(true, false, 32, 2, 48000, 7), None);
        assert_eq!(
            format_json(48000, 2, SampleFormat::F32Le, 8, 0xab),
            "{\"scope\":\"WASAPI endpoint loopback not acoustic output\",\"sample_rate\":48000,\"channels\":2,\"sample_format\":\"f32le\",\"block_align\":8,\"endpoint_token\":\"00000000000000ab\",\"qpc_units\":\"100ns\"}\n"
        );
        assert_eq!(capture_seconds("60"), Some(60));
        assert_eq!(capture_seconds("0"), None);
        assert_eq!(capture_seconds("1801"), None);
        assert_eq!(capture_seconds("60s"), None);
    }
}
