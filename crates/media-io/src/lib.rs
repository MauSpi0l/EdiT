pub mod descriptor;
pub mod rust_nativo;
pub mod dolby_vision;
pub mod camara;
pub mod ffv1;
pub mod distribucion;
pub mod motor;
pub mod png;
pub mod jpeg;
pub mod native;
pub mod preview;
pub mod reconocimiento;
pub mod fuzz_bancos;
use douno_core::*;
use std::{io::Read,path::Path,process::{Command,Output}};
use sha2::{Digest,Sha256};
pub fn hash(p:&Path)->Result<String>{let mut f=std::fs::File::open(p)?;let mut h=Sha256::new();let mut b=[0;65536];loop{let n=f.read(&mut b)?;if n==0{break}h.update(&b[..n]);}Ok(format!("{:x}",h.finalize()))}
pub fn ffmpeg()->Command{Command::new(std::env::var_os("DOUNO_FFMPEG").unwrap_or_else(||"ffmpeg".into()))}
/// Tope de stdout vía `checked` (el mayor uso legítimo es PCM f32 de
/// 30 min ≈ 346 MiB); stderr se conserva como cola de 64 KiB.
pub const CHECKED_MAX_STDOUT: usize = 512 * 1024 * 1024;
const CHECKED_STDERR_TAIL: usize = 64 * 1024;
/// Timeout por defecto de `checked`. Es generoso porque también
/// codifica renders largos; `DOUNO_CHECKED_TIMEOUT_SECS` lo ajusta y
/// los probes usan `checked_timeout` corto. Antes no había timeout:
/// un FFmpeg colgado bloqueaba para siempre (hallazgo de auditoría).
pub fn checked_timeout_default() -> std::time::Duration {
    std::env::var("DOUNO_CHECKED_TIMEOUT_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|s| *s > 0)
        .map(std::time::Duration::from_secs)
        .unwrap_or(std::time::Duration::from_secs(3600))
}
pub fn checked(c: &mut Command) -> Result<Output> {
    checked_timeout(c, checked_timeout_default())
}
pub fn checked_timeout(c: &mut Command, timeout: std::time::Duration) -> Result<Output> {
    use std::process::Stdio;
    let program = c.get_program().to_string_lossy().into_owned();
    let mut child = c
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut out_pipe = child.stdout.take().ok_or("missing stdout")?;
    let mut err_pipe = child.stderr.take().ok_or("missing stderr")?;
    let out_thread = std::thread::spawn(move || {
        let mut data = Vec::new();
        let res = out_pipe
            .by_ref()
            .take(CHECKED_MAX_STDOUT as u64 + 1)
            .read_to_end(&mut data)
            .map(|_| data);
        let _ = std::io::copy(&mut out_pipe, &mut std::io::sink());
        res
    });
    let err_thread = std::thread::spawn(move || {
        let mut tail: Vec<u8> = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            match err_pipe.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    tail.extend_from_slice(&buf[..n]);
                    if tail.len() > CHECKED_STDERR_TAIL {
                        tail.drain(..tail.len() - CHECKED_STDERR_TAIL);
                    }
                }
            }
        }
        tail
    });
    let began = std::time::Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait()? {
            break s;
        }
        if began.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            return Err(
                format!("process timed out after {}s: {program}", timeout.as_secs()).into(),
            );
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    };
    let stdout = out_thread.join().map_err(|_| "stdout reader panicked")??;
    let stderr = err_thread.join().map_err(|_| "stderr reader panicked")?;
    if stdout.len() > CHECKED_MAX_STDOUT {
        return Err(format!("process output exceeds budget: {program}").into());
    }
    if !status.success() {
        return Err(format!("process failed: {}", String::from_utf8_lossy(&stderr)).into());
    }
    Ok(Output { status, stdout, stderr })
}
#[cfg(all(test, unix))]
mod checked_tests {
    use super::*;
    #[test]
    fn timeout_kills_hung_process() {
        let began = std::time::Instant::now();
        let err = checked_timeout(
            Command::new("/bin/sh").args(["-c", "sleep 30"]),
            std::time::Duration::from_millis(200),
        )
        .unwrap_err();
        assert!(err.to_string().contains("timed out"), "{err}");
        assert!(began.elapsed() < std::time::Duration::from_secs(5));
    }
    #[test]
    fn output_and_failure_still_reported() {
        let out = checked_timeout(
            Command::new("/bin/sh").args(["-c", "printf hola; printf aviso >&2"]),
            std::time::Duration::from_secs(10),
        )
        .unwrap();
        assert_eq!(out.stdout, b"hola");
        assert_eq!(out.stderr, b"aviso");
        let err = checked_timeout(
            Command::new("/bin/sh").args(["-c", "printf mal >&2; exit 3"]),
            std::time::Duration::from_secs(10),
        )
        .unwrap_err();
        assert!(err.to_string().contains("mal"), "{err}");
    }
}
/// Probe (duración en muestras 48 kHz, ¿tiene audio?). Y4M y WAV PCM
/// se resuelven con el motor nativo por contenido, sin ffprobe; el
/// resto va a ffprobe. El probe nativo completo, con su alcance
/// declarado, es `motor::probe_nativo`.
pub fn probe(p:&Path)->Result<(u64,bool)>{Ok(probe_con_decision(p)?.0)}
/// Probe con la decisión de motor visible: nativo completo por
/// defecto; ffprobe solo como excepción declarada (incluido el
/// ISO-BMFF de solo cabecera, que no puede afirmar si hay audio).
pub fn probe_con_decision(p:&Path)->Result<((u64,bool),motor::Decision)>{
 if let Ok(n)=motor::probe_nativo(p){if !n.solo_cabecera{
  let d=motor::decidir(motor::Operacion::Probe,p,motor::Solicitud::Auto)?;
  return Ok(((n.duracion_muestras,n.tiene_audio),d));}}
 let decision=motor::Decision{motor:motor::Motor::Ffmpeg,excepcion:true,
  motivo:"auto: excepción declarada — el probe nativo no cubre este material con la información pedida (duración + ¿audio?); trabaja ffprobe solo en esta frontera".into()};
 let o=checked_timeout(Command::new(std::env::var_os("DOUNO_FFPROBE").unwrap_or_else(||"ffprobe".into())).args(["-v","error","-show_streams","-show_format","-of","json"]).arg(p),std::time::Duration::from_secs(120))?;let v:serde_json::Value=serde_json::from_slice(&o.stdout)?;let streams=v["streams"].as_array().ok_or("no streams")?;let video=streams.iter().find(|s|s["codec_type"]=="video").ok_or("no video stream")?;let d=video["duration"].as_str().or_else(||v["format"]["duration"].as_str()).ok_or("no duration")?.parse::<f64>()?;if !d.is_finite() || d<=0.0{return Err("invalid duration".into());}Ok((((d*SR as f64).floor() as u64,streams.iter().any(|s|s["codec_type"]=="audio")),decision))}
pub fn audio(p:&Path)->Result<Vec<f32>>{audio_with(p,true)}
/// Audio mono 48 kHz. `allow_external=false` es el motor nativo solo
/// (abstención con motivo si el material sale de su perfil, sin caer
/// a FFmpeg). Con externo permitido: nativo si el perfil lo cubre,
/// Craft si `DOUNO_CRAFT_MEDIA`+`DOUNO_MEDIA_PROVIDER=craft` lo pide
/// (opt-in histórico), y si no FFmpeg. La decisión explícita por
/// motor vive en `motor::audio_mono48`.
pub fn audio_with(p:&Path,allow_external:bool)->Result<Vec<f32>>{Ok(audio_con_decision(p,allow_external)?.0)}
/// Audio mono 48 kHz con decisión visible, reenrutado por el
/// contrato `motor::decidir`: nativo primero siempre que cubra el
/// material; Craft solo opt-in histórico declarado; FFmpeg solo
/// como excepción declarada de la frontera.
pub fn audio_con_decision(p:&Path,allow_external:bool)->Result<(Vec<f32>,motor::Decision)>{
 if !allow_external{let d=motor::decidir(motor::Operacion::AudioMono48,p,motor::Solicitud::Solo(motor::Motor::Nativo))?;return Ok((motor::audio_mono48(p,motor::Solicitud::Solo(motor::Motor::Nativo))?,d))}
 let d=motor::decidir(motor::Operacion::AudioMono48,p,motor::Solicitud::Auto)?;
 if d.motor==motor::Motor::Nativo{return Ok((motor::audio_mono48(p,motor::Solicitud::Solo(motor::Motor::Nativo))?,d))}
 if std::env::var_os("DOUNO_MEDIA_PROVIDER").as_deref()==Some(std::ffi::OsStr::new("craft")){
  let d=motor::Decision{motor:motor::Motor::Craft,excepcion:true,
   motivo:format!("auto: excepción declarada — {}; trabaja Craft opt-in (DOUNO_MEDIA_PROVIDER=craft) en esta frontera",d.motivo)};
  return Ok((craft_provider::audio_mono48(p)?,d));}
 Ok((audio_ffmpeg(p)?,d))}
pub(crate) fn audio_ffmpeg(p:&Path)->Result<Vec<f32>>{let o=checked(ffmpeg().args(["-v","error","-nostdin","-i"]).arg(p).args(["-map","0:a:0","-vn","-ac","1","-ar","48000","-t","1800","-f","f32le","pipe:1"]))?;Ok(o.stdout.chunks_exact(4).map(|b|f32::from_le_bytes([b[0],b[1],b[2],b[3]])).collect())}
pub fn gray_frames(p:&Path)->Result<Vec<u8>>{motor::gris5(p,motor::Solicitud::Auto)}
pub(crate) fn gray_ffmpeg(p:&Path)->Result<Vec<u8>>{let o=checked(ffmpeg().args(["-v","error","-nostdin","-i"]).arg(p).args(["-an","-t","1800","-vf","fps=5,scale=96:54,format=gray","-f","rawvideo","-threads","1","pipe:1"]))?;Ok(o.stdout)}
pub fn natural_cmp(a:&str,b:&str)->std::cmp::Ordering{fn parts(s:&str)->Vec<(bool,String)>{let mut out:Vec<(bool,String)>=vec![];for c in s.to_lowercase().chars(){let digit=c.is_ascii_digit();if let Some((d,t))=out.last_mut()&& *d==digit{t.push(c);continue}out.push((digit,c.to_string()));}out}let aa=parts(a);let bb=parts(b);for ((ad,av),(bd,bv)) in aa.iter().zip(&bb){let cmp=if *ad&&*bd{let x=av.trim_start_matches('0');let y=bv.trim_start_matches('0');x.len().cmp(&y.len()).then_with(||x.cmp(y)).then_with(||av.len().cmp(&bv.len()))}else{av.cmp(bv)};if !cmp.is_eq(){return cmp;}}aa.len().cmp(&bb.len()).then_with(||a.cmp(b))}
pub mod vfr;

pub mod provider;

pub mod filmcraft_sniff;

pub mod craft_interleave;
pub mod craft_provider;

pub mod craft_channel;

pub mod format_router;

pub mod craft_session;

pub mod verified_lease;

pub mod temporal_index;

pub mod gpu_decode;

/// Opaque SDR YUV -> RGB16 planar -> packed RGBA16. The explicit planar
/// boundary avoids a corrupt direct YUV-to-RGBA64 path in FFmpeg 8.0.1.
/// No 8-bit intermediate, no transfer/primaries change. Alpha sources must
/// use their existing alpha-preserving route, not this opaque-only helper.
pub fn opaque709_rgba64_filter(w:usize,h:usize)->String{format!("scale={w}:{h}:in_color_matrix=bt709:out_range=pc:flags=bilinear,format=gbrp16le,format=rgba64le")}
#[cfg(test)]mod opaque709_filter_tests{#[test]fn preserves_planar16_boundary(){assert_eq!(super::opaque709_rgba64_filter(64,48),"scale=64:48:in_color_matrix=bt709:out_range=pc:flags=bilinear,format=gbrp16le,format=rgba64le");}}
pub mod pcm24;

pub mod native_inspector;

pub mod native_tracks;

pub mod native_nal;

pub mod native_parameters;

pub mod native_reconstruct;

pub mod native_surface;

pub mod native_cavlc;

pub mod native_slice;

#[cfg(all(windows, feature="native-mf"))]
pub mod native_mf;
