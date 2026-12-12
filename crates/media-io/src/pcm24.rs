//! E10. Seek directly in managed stereo PCM24 WAV at 48 kHz.
//! Conversion uses exact signed integer scaling; no resampling or channel mixing.
use douno_core::Result;
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
};
fn u32le(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}
fn u16le(b: &[u8]) -> u16 {
    u16::from_le_bytes([b[0], b[1]])
}
fn layout(f: &mut File) -> Result<(u64, u64)> {
    let mut h = [0; 12];
    f.read_exact(&mut h)?;
    let end = 8 + u64::from(u32le(&h[4..]));
    if &h[..4] != b"RIFF" || &h[8..] != b"WAVE" || end != f.metadata()?.len() {
        return Err("RIFF truncado o no compatible".into());
    }
    let mut fmt = false;
    let mut data = None;
    let mut chunks = 0;
    while f.stream_position()? < end {
        chunks += 1;
        if chunks > 4096 {
            return Err("Exceso de bloques WAV".into());
        }
        let mut hdr = [0; 8];
        f.read_exact(&mut hdr)?;
        let n = u64::from(u32le(&hdr[4..]));
        let offset = f.stream_position()?;
        let next = offset + n + (n % 2);
        if next > end {
            return Err("Bloque WAV truncado".into());
        }
        match &hdr[..4] {
            b"fmt " => {
                if fmt || n < 16 {
                    return Err("Formato WAV inválido".into());
                }
                let mut b = [0; 40];
                f.read_exact(&mut b[..n.min(40) as usize])?;
                let extended = u16le(&b) == 65534
                    && n >= 40
                    && u16le(&b[16..]) == 22
                    && u16le(&b[18..]) == 24
                    && matches!(u32le(&b[20..]), 0 | 3)
                    && b[24..] == [1, 0, 0, 0, 0, 0, 16, 0, 128, 0, 0, 170, 0, 56, 155, 113];
                if !(u16le(&b) == 1 || extended)
                    || u16le(&b[2..]) != 2
                    || u32le(&b[4..]) != 48000
                    || u32le(&b[8..]) != 288000
                    || u16le(&b[12..]) != 6
                    || u16le(&b[14..]) != 24
                {
                    return Err("Se requiere PCM24 estéreo a 48 kHz".into());
                }
                fmt = true;
            }
            b"data" => {
                if data.is_some() || n == 0 || n % 6 != 0 {
                    return Err("Datos PCM desalineados".into());
                }
                data = Some((offset, n / 6));
            }
            _ => {}
        }
        f.seek(SeekFrom::Start(next))?;
    }
    if !fmt {
        return Err("Falta formato WAV".into());
    }
    data.ok_or_else(|| "Faltan muestras".into())
}
pub fn decode(
    path: &Path,
    first: u64,
    count: u64,
    out: &mut impl Write,
    cancel: impl Fn() -> bool,
) -> Result<()> {
    let mut f = File::open(path)?;
    let (base, total) = layout(&mut f)?;
    if count == 0 || first.checked_add(count).is_none_or(|end| end > total) {
        return Err("Intervalo PCM fuera de rango".into());
    }
    f.seek(SeekFrom::Start(base + first * 6))?;
    let mut input = [0u8; 4096 * 6];
    let mut output = [0u8; 4096 * 8];
    let mut left = count;
    while left > 0 {
        if cancel() {
            return Err("Cancelado".into());
        }
        let n = left.min(4096) as usize;
        f.read_exact(&mut input[..6 * n])?;
        for (v, dst) in input[..6 * n]
            .chunks_exact(3)
            .zip(output.chunks_exact_mut(4))
        {
            let signed = i32::from_le_bytes([0, v[0], v[1], v[2]]) >> 8;
            dst.copy_from_slice(&(signed as f32 / 8388608.).to_le_bytes());
        }
        out.write_all(&output[..8 * n])?;
        left -= n as u64;
    }
    Ok(())
}
