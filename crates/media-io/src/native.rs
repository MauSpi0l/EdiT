//! Perfil nativo de imagen: Y4M progresivo BT.709 rango limitado.
//!
//! Perfil base histórico: 8-bit 4:2:0 (`C420`/`C420jpeg`), identidad
//! bit a bit. Perfil extendido (conform propio, declarado): 8-bit
//! 4:2:2 (`C422`), 10-bit 4:2:0 (`C420p10`) y 10-bit 4:2:2
//! (`C422p10`), muestras u16 LE en los 10 bits bajos. Todo lector
//! entrega el fotograma canónico del editor (8-bit 4:2:0 centrado,
//! `W·H·3/2` bytes): el conform vive aquí y ningún consumidor
//! reinterpreta planos. Conversión declarada:
//! - 10→8 bit: `(v+2)>>2` (el rango limitado 10-bit es 4× el de
//!   8-bit: 64↔16, 940↔235, 512↔128, 960↔240; exacto en múltiplos
//!   de 4, error ≤ 2 niveles de 10-bit al volver).
//! - 4:2:2→4:2:0: croma co-sitiado a la izquierda y por fila pasa a
//!   centrado con filtro horizontal [3,1]/4 y vertical [1,1]/2 en
//!   la profundidad de origen, borde replicado.
//! - Expansión (salida en perfil extendido): 8→10 bit `v<<2`
//!   exacto; 4:2:0→4:2:2 replica filas de croma (la ida/vuelta de
//!   croma no es identidad: se mide, no se finge).
//! Abstenciones declaradas: 4:4:4, mono, 12/14/16-bit, entrelazado,
//! dimensiones impares, rango completo declarado
//! (`XCOLORRANGE=FULL`: no se reinterpreta como limitado) y muestras
//! de 10-bit fuera de 0..=1023 al leer el fotograma.
use douno_core::{Result,SR};
use std::{fs::File,io::{BufRead,BufReader,Read,Seek,SeekFrom,Write},path::Path};
const MAX_PIXELS:usize=7680*4320;
const MAX_SECONDS:u64=1800;
fn line(r:&mut impl BufRead)->Result<Vec<u8>>{let mut s=Vec::new();let n=(&mut *r).take(1024).read_until(b'\n',&mut s)?;if n>0&&!s.ends_with(b"\n"){return Err("invalid or oversized Y4M header".into())}Ok(s)}

/// Perfil de imagen Y4M del motor nativo. Enumeración canónica:
/// catálogo y superficies derivan de aquí.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PerfilY4m {
    /// 8-bit 4:2:0 centrado: el perfil histórico, identidad exacta.
    #[default]
    Base420,
    /// 8-bit 4:2:2: conform de croma al canónico.
    Extendido422,
    /// 10-bit 4:2:0: conform de profundidad al canónico.
    Extendido420Diez,
    /// 10-bit 4:2:2: conform de croma y profundidad.
    Extendido422Diez,
}
impl PerfilY4m {
    pub const TODOS: [Self; 4] = [
        Self::Base420,
        Self::Extendido422,
        Self::Extendido420Diez,
        Self::Extendido422Diez,
    ];
    /// Etiqueta `C…` de cabecera Y4M (detalle técnico).
    pub fn etiqueta(self) -> &'static str {
        match self {
            Self::Base420 => "C420jpeg",
            Self::Extendido422 => "C422",
            Self::Extendido420Diez => "C420p10",
            Self::Extendido422Diez => "C422p10",
        }
    }
    /// Nombre canónico para CLI/journal (sin jerga de códec en la
    /// superficie principal; esto es el detalle avanzado).
    pub fn nombre(self) -> &'static str {
        match self {
            Self::Base420 => "base",
            Self::Extendido422 => "color-detallado",
            Self::Extendido420Diez => "profundidad-alta",
            Self::Extendido422Diez => "color-y-profundidad",
        }
    }
    pub fn desde_nombre(texto: &str) -> Result<Self> {
        Self::TODOS
            .into_iter()
            .find(|p| p.nombre() == texto || p.etiqueta().eq_ignore_ascii_case(texto))
            .ok_or_else(|| {
                format!(
                    "perfil de salida desconocido {texto:?}: usa base, color-detallado, \
                     profundidad-alta o color-y-profundidad"
                )
                .into()
            })
    }
    /// Qué significa para quien edita, sin jerga.
    pub fn descripcion_editor(self) -> &'static str {
        match self {
            Self::Base420 => "el formato de trabajo de siempre",
            Self::Extendido422 => "más detalle de color, como graban muchas cámaras",
            Self::Extendido420Diez => "más niveles de tono, para corregir sin bandas",
            Self::Extendido422Diez => "más detalle de color y más niveles de tono",
        }
    }
    pub fn es_extendido(self) -> bool {
        self != Self::Base420
    }
    fn diez_bits(self) -> bool {
        matches!(self, Self::Extendido420Diez | Self::Extendido422Diez)
    }
    fn es_422(self) -> bool {
        matches!(self, Self::Extendido422 | Self::Extendido422Diez)
    }
    fn bytes_muestra(self) -> usize {
        if self.diez_bits() { 2 } else { 1 }
    }
    /// Bytes de un fotograma crudo en este perfil.
    pub fn bytes_fotograma(self, w: usize, h: usize) -> usize {
        let muestras = if self.es_422() {
            w * h * 2
        } else {
            w * h * 3 / 2
        };
        muestras * self.bytes_muestra()
    }
    fn desde_etiqueta(tag: &str) -> Option<Self> {
        match tag {
            "C420" | "C420jpeg" => Some(Self::Base420),
            "C422" => Some(Self::Extendido422),
            "C420p10" => Some(Self::Extendido420Diez),
            "C422p10" => Some(Self::Extendido422Diez),
            _ => None,
        }
    }
}

fn muestra(crudo: &[u8], perfil: PerfilY4m, i: usize) -> Result<u32> {
    if perfil.diez_bits() {
        let v = u16::from_le_bytes([crudo[2 * i], crudo[2 * i + 1]]);
        if v > 1023 {
            return Err(format!(
                "abstención de motor: muestra de 10-bit fuera de rango ({v} > 1023); \
                 el material no sigue el perfil extendido declarado"
            )
            .into());
        }
        Ok(u32::from(v))
    } else {
        Ok(u32::from(crudo[i]))
    }
}
fn a_ocho(perfil: PerfilY4m, v: u32) -> u8 {
    if perfil.diez_bits() {
        (((v + 2) >> 2).min(255)) as u8
    } else {
        v as u8
    }
}

/// Conform de un fotograma crudo del perfil al canónico del editor
/// (8-bit 4:2:0). Base = copia exacta. Ver cabecera del módulo.
pub fn conformar_a_canonico(
    perfil: PerfilY4m,
    w: usize,
    h: usize,
    crudo: &[u8],
    out: &mut Vec<u8>,
) -> Result<()> {
    if crudo.len() != perfil.bytes_fotograma(w, h) {
        return Err("fotograma crudo de tamaño inesperado para su perfil".into());
    }
    out.resize(w * h * 3 / 2, 0);
    if perfil == PerfilY4m::Base420 {
        out.copy_from_slice(crudo);
        return Ok(());
    }
    for (i, destino) in out.iter_mut().take(w * h).enumerate() {
        *destino = a_ocho(perfil, muestra(crudo, perfil, i)?);
    }
    let (cw, ch) = (w / 2, h / 2);
    for plano in 0..2 {
        let destino = w * h + plano * cw * ch;
        if perfil.es_422() {
            // Croma fuente: cw×h, co-sitiado a la izquierda.
            let base = w * h + plano * cw * h;
            for y in 0..ch {
                for x in 0..cw {
                    let x1 = (x + 1).min(cw - 1);
                    let mut suma = 0u32;
                    for (fila, peso_v) in [(2 * y, 1u32), (2 * y + 1, 1)] {
                        let a = muestra(crudo, perfil, base + fila * cw + x)?;
                        let b = muestra(crudo, perfil, base + fila * cw + x1)?;
                        suma += peso_v * (3 * a + b);
                    }
                    // (3a+b)/4 horizontal × (par)/2 vertical, redondeo.
                    let v = (suma + 4) / 8;
                    out[destino + y * cw + x] = a_ocho(perfil, v);
                }
            }
        } else {
            let base = w * h + plano * cw * ch;
            for i in 0..cw * ch {
                out[destino + i] = a_ocho(perfil, muestra(crudo, perfil, base + i)?);
            }
        }
    }
    Ok(())
}

/// Expansión del fotograma canónico a un perfil de salida. Base =
/// copia exacta; 10-bit = `v<<2`; 4:2:2 replica filas de croma.
pub fn expandir_desde_canonico(
    perfil: PerfilY4m,
    w: usize,
    h: usize,
    canonico: &[u8],
    out: &mut Vec<u8>,
) -> Result<()> {
    if canonico.len() != w * h * 3 / 2 {
        return Err("fotograma canónico de tamaño inesperado".into());
    }
    out.resize(perfil.bytes_fotograma(w, h), 0);
    if perfil == PerfilY4m::Base420 {
        out.copy_from_slice(canonico);
        return Ok(());
    }
    let poner = |out: &mut [u8], i: usize, v: u8| {
        if perfil.diez_bits() {
            let v16 = u16::from(v) << 2;
            out[2 * i..2 * i + 2].copy_from_slice(&v16.to_le_bytes());
        } else {
            out[i] = v;
        }
    };
    for (i, &v) in canonico.iter().take(w * h).enumerate() {
        poner(out, i, v);
    }
    let (cw, ch) = (w / 2, h / 2);
    for plano in 0..2 {
        let fuente = w * h + plano * cw * ch;
        if perfil.es_422() {
            let base = w * h + plano * cw * h;
            for y in 0..h {
                for x in 0..cw {
                    poner(out, base + y * cw + x, canonico[fuente + (y / 2) * cw + x]);
                }
            }
        } else {
            let base = w * h + plano * cw * ch;
            for i in 0..cw * ch {
                poner(out, base + i, canonico[fuente + i]);
            }
        }
    }
    Ok(())
}

pub struct Y4m {reader:BufReader<File>,pub width:usize,pub height:usize,pub fps_num:u64,pub fps_den:u64,pub perfil:PerfilY4m,offsets:Vec<u64>,size:usize,crudo:Vec<u8>}
impl Y4m {
 pub fn open(path:&Path)->Result<Self>{Self::open_mode(path,false)}
 pub fn open_strict(path:&Path)->Result<Self>{Self::open_mode(path,true)}
 fn open_mode(path:&Path,strict:bool)->Result<Self>{let f=File::open(path)?;let len=f.metadata()?.len();let mut reader=BufReader::new(f);let hdr=line(&mut reader)?;let text=std::str::from_utf8(&hdr)?;let mut tokens=text.split_whitespace();if tokens.next()!=Some("YUV4MPEG2"){return Err("not Y4M".into())}let(mut w,mut h,mut rate,mut progressive,mut perfil)=(0usize,0usize,(0u64,0u64),false,None);
  for t in tokens{if let Some(v)=t.strip_prefix('W'){w=v.parse()?}else if let Some(v)=t.strip_prefix('H'){h=v.parse()?}else if let Some(v)=t.strip_prefix('F'){let(a,b)=v.split_once(':').ok_or("bad Y4M fps")?;rate=(a.parse()?,b.parse()?)}else if t.starts_with('I'){progressive=t=="Ip"}else if t.starts_with('C'){perfil=PerfilY4m::desde_etiqueta(t);if perfil.is_none(){return Err(format!("abstención de motor: material Y4M {t} fuera del perfil nativo (base C420/C420jpeg y extendido C422/C420p10/C422p10); no se reinterpreta").into())}}else if t=="XCOLORRANGE=FULL"{return Err("abstención de motor: material Y4M de rango completo declarado; el perfil nativo es rango limitado y no lo reinterpreta en silencio".into())}else if t.starts_with('A') && !matches!(t,"A1:1"|"A0:0"){return Err("non-square pixel aspect unsupported".into())}}
  let pixels=w.checked_mul(h).ok_or("Y4M dimensions overflow")?;let Some(perfil)=perfil else{return Err("unsupported Y4M profile (missing chroma tag)".into())};if w==0||h==0||w%2!=0||h%2!=0||pixels>MAX_PIXELS||!progressive||rate.0==0||rate.1==0||rate.0>120_000||rate.1>100_000||rate.0>120*rate.1{return Err("unsupported Y4M profile (progressive, even dimensions, base C420/C420jpeg or extended C422/C420p10/C422p10)".into())}let size=perfil.bytes_fotograma(w,h);let mut offsets=Vec::new();loop{let frame=line(&mut reader)?;if frame.is_empty(){break}if !(frame==b"FRAME\n"||(!strict&&frame.starts_with(b"FRAME "))){return Err("bad Y4M frame header".into())}let start=reader.stream_position()?;let end=start.checked_add(size as u64).ok_or("frame overflow")?;if end>len{return Err("truncated Y4M frame".into())}offsets.push(start);if offsets.len() as u64*rate.1>=MAX_SECONDS*rate.0{return Err("Y4M duration limit <30 min".into())}reader.seek(SeekFrom::Start(end))?;}
  if offsets.is_empty(){return Err("empty Y4M".into())}Ok(Self{reader,width:w,height:h,fps_num:rate.0,fps_den:rate.1,perfil,offsets,size,crudo:Vec::new()})
 }
 pub fn duration(&self)->u64{((self.offsets.len() as u128*SR as u128*self.fps_den as u128)/self.fps_num as u128)as u64}
 pub fn frame_count(&self)->usize{self.offsets.len()}
 pub fn frame_at(&mut self,sample:u64,buf:&mut Vec<u8>)->Result<()>{let i=((sample as u128*self.fps_num as u128)/(SR as u128*self.fps_den as u128))as usize;self.read_ordinal(i,buf)}
 /// Fotograma canónico del editor (8-bit 4:2:0): en perfil
 /// extendido se conforma al leer, con la conversión declarada en
 /// la cabecera del módulo.
 pub fn read_ordinal(&mut self,i:usize,buf:&mut Vec<u8>)->Result<()>{let start=*self.offsets.get(i).ok_or("sample outside Y4M")?;self.reader.seek(SeekFrom::Start(start))?;if self.perfil==PerfilY4m::Base420{buf.resize(self.size,0);self.reader.read_exact(buf)?;return Ok(())}let mut crudo=std::mem::take(&mut self.crudo);crudo.resize(self.size,0);let leido=self.reader.read_exact(&mut crudo).map_err(|e|->Box<dyn std::error::Error+Send+Sync>{Box::new(e)});let r=leido.and_then(|()|conformar_a_canonico(self.perfil,self.width,self.height,&crudo,buf));self.crudo=crudo;r}
 /// Gris 96×54 del fotograma en `sample`, idéntico al muestreo
 /// histórico `frame[(y*H/54)*W + x*W/96]`, pero leyendo solo las
 /// 54 filas luma necesarias: memoria acotada a una fila fuente
 /// (`row`, reutilizable) + la salida, en vez del fotograma
 /// completo (1,5·W·H; a 8K serían ~50 MB para sacar 5 KB).
 /// Con H ≤ 36 las filas pedidas cubren el plano entero y se lee
 /// el fotograma de una vez, que es menos E/S. En perfil de
 /// 10-bit la luma se conforma muestra a muestra con la misma
 /// conversión declarada; el 4:2:2 no toca la luma.
 pub fn gray96x54_at(&mut self,sample:u64,row:&mut Vec<u8>,out:&mut Vec<u8>)->Result<()>{
  let i=((sample as u128*self.fps_num as u128)/(SR as u128*self.fps_den as u128))as usize;
  let start=*self.offsets.get(i).ok_or("sample outside Y4M")?;
  let bytes=self.perfil.bytes_muestra();
  let perfil=self.perfil;let gris=|fila:&[u8],x:usize|->Result<u8>{Ok(a_ocho(perfil,muestra(fila,perfil,x)?))};
  out.clear();
  if self.height<=36{
   self.reader.seek(SeekFrom::Start(start))?;
   row.resize(self.size,0);
   self.reader.read_exact(row)?;
   for y in 0..54{for x in 0..96{out.push(gris(row,(y*self.height/54)*self.width+x*self.width/96)?);}}
   return Ok(());
  }
  row.resize(self.width*bytes,0);
  let mut fila_anterior:Option<usize>=None;
  for y in 0..54{
   let sy=y*self.height/54;
   if fila_anterior!=Some(sy){
    self.reader.seek(SeekFrom::Start(start+(sy*self.width*bytes) as u64))?;
    self.reader.read_exact(row)?;
    fila_anterior=Some(sy);
   }
   for x in 0..96{out.push(gris(row,x*self.width/96)?);}
  }
  Ok(())
 }
}
pub fn is_y4m(p:&Path)->bool{p.extension().is_some_and(|s|s.eq_ignore_ascii_case("y4m"))}
pub fn is_wav(p:&Path)->bool{p.extension().is_some_and(|s|s.eq_ignore_ascii_case("wav"))}
pub struct Pcm {pub channels:u16,pub data:Vec<i16>}
impl Pcm {pub fn frames(&self)->usize{self.data.len()/self.channels as usize}pub fn mono(&self)->Vec<f32>{self.data.chunks_exact(self.channels as usize).map(|c|c.iter().map(|&v|v as f32/32768.).sum::<f32>()/self.channels as f32).collect()}}
fn u16le(b:&[u8])->u16{u16::from_le_bytes([b[0],b[1]])}fn u32le(b:&[u8])->u32{u32::from_le_bytes([b[0],b[1],b[2],b[3]])}

/// Lector WAV PCM16 48 kHz en flujo con acceso aleatorio y memoria
/// acotada: una caché de bloque de 4096 cuadros (≤16 KiB) en vez de
/// la pista entera (`read_wav48` cuesta 4 B/muestra estéreo: a
/// 30 min, ~346 MB por pista). Mismas muestras exactas que
/// `read_wav48`; fuera de rango devuelve 0, como el relleno
/// histórico de la mezcla. A 44,1 kHz devuelve `None`: el
/// resampleo sinc necesita contexto y sigue materializado
/// (declarado, no disfrazado).
pub struct WavFlujo {
    file: File,
    pub channels: u16,
    data_start: u64,
    frames: usize,
    cache_start: usize,
    cache: Vec<i16>,
}
impl WavFlujo {
    pub fn abrir(p: &Path) -> Result<Option<Self>> {
        let (mut file, channels, size, rate) = wav_layout_rates(p, &[44_100, SR as u32])?;
        if rate != SR as u32 {
            return Ok(None);
        }
        let data_start = file.stream_position()?;
        Ok(Some(Self {
            file,
            channels,
            data_start,
            frames: (size / (channels as u64 * 2)) as usize,
            cache_start: usize::MAX,
            cache: Vec::new(),
        }))
    }
    pub fn frames(&self) -> usize {
        self.frames
    }
    /// Muestra exacta del cuadro/canal pedido (0 fuera de rango).
    /// Errores de E/S tras la apertura se propagan: nunca un cero
    /// silencioso por un disco que falla a mitad.
    pub fn muestra(&mut self, frame: usize, canal: usize) -> Result<i16> {
        if frame >= self.frames || canal >= self.channels as usize {
            return Ok(0);
        }
        const BLOQUE: usize = 4096;
        if self.cache.is_empty()
            || frame < self.cache_start
            || frame >= self.cache_start + self.cache.len() / self.channels as usize
        {
            let inicio = frame / BLOQUE * BLOQUE;
            let n = BLOQUE.min(self.frames - inicio);
            let mut bytes = vec![0u8; n * self.channels as usize * 2];
            self.file.seek(SeekFrom::Start(
                self.data_start + (inicio * self.channels as usize * 2) as u64,
            ))?;
            self.file.read_exact(&mut bytes)?;
            self.cache = bytes
                .chunks_exact(2)
                .map(|b| i16::from_le_bytes([b[0], b[1]]))
                .collect();
            self.cache_start = inicio;
        }
        Ok(self.cache[(frame - self.cache_start) * self.channels as usize + canal])
    }
}
fn wav_layout(p:&Path)->Result<(File,u16,u64)>{let(f,ch,size,_)=wav_layout_rates(p,&[SR as u32])?;Ok((f,ch,size))}
fn wav_layout_rates(p:&Path,rates:&[u32])->Result<(File,u16,u64,u32)>{let mut f=File::open(p)?;let len=f.metadata()?.len();let mut h=[0;12];f.read_exact(&mut h)?;if &h[..4]!=b"RIFF"||&h[8..]!=b"WAVE"{return Err("not RIFF/WAVE".into())}let limit=8+u32le(&h[4..8])as u64;if limit>len||limit<12{return Err("invalid RIFF size".into())}let mut fmt=None;let mut data=None;
 while f.stream_position()?+8<=limit{let mut c=[0;8];f.read_exact(&mut c)?;let size=u32le(&c[4..])as u64;let start=f.stream_position()?;let end=start.checked_add(size+size%2).ok_or("WAV overflow")?;if end>limit{return Err("truncated WAV chunk".into())}if &c[..4]==b"fmt "{if size<16{return Err("short WAV format".into())}let mut b=[0;16];f.read_exact(&mut b)?;let ch=u16le(&b[2..4]);if u16le(&b[..2])!=1||!matches!(ch,1|2)||!rates.contains(&u32le(&b[4..8]))||u16le(&b[14..16])!=16||u16le(&b[12..14])!=ch*2||u32le(&b[8..12])!=u32le(&b[4..8])*ch as u32*2{return Err("native WAV requires PCM16 mono/stereo at a supported rate".into())}fmt=Some((ch,u32le(&b[4..8])));}else if &c[..4]==b"data"{if data.is_some(){return Err("multiple WAV data chunks".into())}data=Some((start,size));}f.seek(SeekFrom::Start(end))?;}
 let (channels,rate)=fmt.ok_or("missing WAV fmt")?;let(start,size)=data.ok_or("missing WAV data")?;if size==0||size%(channels as u64*2)!=0||size>=MAX_SECONDS*rate as u64*channels as u64*2{return Err("invalid WAV duration/alignment".into())}f.seek(SeekFrom::Start(start))?;Ok((f,channels,size,rate))}

/// Audio mono 48 kHz en flujo: entrega bloques de ≤4096 muestras a
/// `sink` con memoria acotada (un bloque de bytes + uno f32), sin
/// materializar la pista entera (la API que devuelve `Vec` cuesta
/// 4 B/muestra: 30 min = 345 MB). Misma aritmética y validación
/// PCM16 que la ruta histórica; devuelve el total de muestras.
pub fn wav_mono48_streaming(
    p: &Path,
    sink: &mut dyn FnMut(&[f32]) -> Result<()>,
) -> Result<u64> {
    let (mut file, channels, mut remaining) = wav_layout(p)?;
    let stride = usize::from(channels) * 2;
    let mut bytes = [0u8; 4096 * 4];
    let mut bloque: Vec<f32> = Vec::with_capacity(4096);
    let mut total = 0u64;
    while remaining > 0 {
        let n = remaining.min((4096 * stride) as u64) as usize;
        file.read_exact(&mut bytes[..n])?;
        // Bucle directo por nº de canales, misma aritmética exacta
        // que la cadena de iteradores histórica (suma de canales
        // normalizados / canales): en debug la cadena costaba
        // ~2,7 µs/muestra y el ratio 1×/10× medido era 13,8.
        bloque.resize(n / stride, 0.0);
        if channels == 1 {
            for (i, muestra) in bloque.iter_mut().enumerate() {
                *muestra =
                    i16::from_le_bytes([bytes[2 * i], bytes[2 * i + 1]]) as f32 / 32768.;
            }
        } else {
            for (i, muestra) in bloque.iter_mut().enumerate() {
                let l = i16::from_le_bytes([bytes[4 * i], bytes[4 * i + 1]]) as f32 / 32768.;
                let r = i16::from_le_bytes([bytes[4 * i + 2], bytes[4 * i + 3]]) as f32 / 32768.;
                *muestra = (l + r) / 2.;
            }
        }
        total += bloque.len() as u64;
        sink(&bloque)?;
        remaining -= n as u64;
    }
    Ok(total)
}

/// Block-based conversion inspired by FilmCraft media/wav.rs. Retain the
/// original PCM16 validation and avoid a second file-sized interleaved buffer.
/// Para material largo preferir [`wav_mono48_streaming`]: esta API
/// devuelve la pista entera en RAM por contrato.
pub fn wav_mono48(p: &Path) -> Result<Vec<f32>> {
    // 44,1 kHz: resampleo propio y downmix (misma media aritmética).
    if let Ok((_, _, rate)) = wav_info48(p)
        && rate != SR as u32
    {
        return Ok(read_wav48(p)?.mono());
    }
    let (_, channels, size) = wav_layout(p)?;
    let mut output = Vec::with_capacity((size / (u64::from(channels) * 2)) as usize);
    wav_mono48_streaming(p, &mut |bloque| {
        output.extend_from_slice(bloque);
        Ok(())
    })?;
    Ok(output)
}

/// Probe WAV PCM16 sin decodificar: (canales, muestras por canal).
pub fn wav_info(p:&Path)->Result<(u16,u64)>{let(_,channels,size)=wav_layout(p)?;Ok((channels,size/(channels as u64*2)))}
pub fn read_wav(p:&Path)->Result<Pcm>{let(f,channels,size)=wav_layout(p)?;let mut r=BufReader::new(f);let mut samples=Vec::with_capacity((size/2)as usize);let mut buf=[0u8;8192];let mut remain=size;while remain>0{let n=remain.min(buf.len()as u64)as usize;r.read_exact(&mut buf[..n])?;samples.extend(buf[..n].chunks_exact(2).map(|b|i16::from_le_bytes([b[0],b[1]])));remain-=n as u64;}Ok(Pcm{channels,data:samples})}
pub fn write_wav(w:&mut impl Write,pcm:&Pcm,frames:usize)->Result<()>{if !matches!(pcm.channels,1|2){return Err("unsupported channel count".into())}let count=frames.checked_mul(pcm.channels as usize).ok_or("audio size overflow")?;let size=u32::try_from(count.checked_mul(2).ok_or("audio size overflow")?)?;let riff=size.checked_add(36).ok_or("RIFF overflow")?;w.write_all(b"RIFF")?;w.write_all(&riff.to_le_bytes())?;w.write_all(b"WAVEfmt ")?;w.write_all(&16u32.to_le_bytes())?;w.write_all(&1u16.to_le_bytes())?;w.write_all(&pcm.channels.to_le_bytes())?;w.write_all(&(SR as u32).to_le_bytes())?;w.write_all(&(SR as u32*pcm.channels as u32*2).to_le_bytes())?;w.write_all(&(pcm.channels*2).to_le_bytes())?;w.write_all(&16u16.to_le_bytes())?;w.write_all(b"data")?;w.write_all(&size.to_le_bytes())?;let mut buf=Vec::with_capacity(8192);for i in 0..count{buf.extend_from_slice(&pcm.data.get(i).copied().unwrap_or(0).to_le_bytes());if buf.len()>=8192{w.write_all(&buf)?;buf.clear();}}w.write_all(&buf)?;Ok(())}
/// Gris 96×54 a 5 fps en flujo: un fotograma (5184 B) por llamada
/// a `sink`, memoria acotada a una fila fuente + ese fotograma,
/// sin fotograma fuente completo ni salida entera en RAM (la API
/// `Vec` cuesta 25,9 KB/s de material: 30 min = 46,6 MB).
/// Devuelve el número de fotogramas entregados.
pub fn gray_streaming(path:&Path,sink:&mut dyn FnMut(&[u8])->Result<()>)->Result<usize>{
 let mut v=Y4m::open(path)?;
 let mut row=Vec::new();
 let mut out=Vec::with_capacity(96*54);
 let mut fotogramas=0usize;
 for sample in (0..v.duration()).step_by((SR/5)as usize){
  v.gray96x54_at(sample,&mut row,&mut out)?;
  sink(&out)?;
  fotogramas+=1;
 }
 Ok(fotogramas)
}
pub fn gray(path:&Path)->Result<Vec<u8>>{
 let mut result=Vec::new();
 gray_streaming(path,&mut |fotograma|{result.extend_from_slice(fotograma);Ok(())})?;
 Ok(result)
}

/// Probe WAV PCM16 44,1/48 kHz sin decodificar: (canales, muestras
/// por canal ya expresadas a 48 kHz, frecuencia de origen). A 44,1
/// la duración a 48 kHz es `round(n·160/147)`, la que produce
/// [`read_wav48`].
/// Rates WAV PCM16 del perfil nativo: 48 kHz exacto y conform
/// propio sinc-Blackman desde estos rates declarados.
pub const RATES_WAV_NATIVO: [u32; 8] = [8_000, 16_000, 22_050, 32_000, 44_100, 48_000, 88_200, 96_000];

fn razon_a_48k(rate: u32) -> (u64, u64) {
    // 48000/rate reducida: salida = entrada · p/q.
    let (mut a, mut b) = (48_000u64, u64::from(rate));
    let (mut x, mut y) = (a, b);
    while y != 0 {
        (x, y) = (y, x % y);
    }
    a /= x;
    b /= x;
    (a, b)
}

pub fn wav_info48(p: &Path) -> Result<(u16, u64, u32)> {
    let (_, channels, size, rate) = wav_layout_rates(p, &RATES_WAV_NATIVO)?;
    let frames = size / (channels as u64 * 2);
    let (pp, q) = razon_a_48k(rate);
    let frames48 = (frames * pp + q / 2) / q;
    Ok((channels, frames48, rate))
}

/// Lee WAV PCM16 mono/estéreo a 48 kHz exacto o a otro rate del
/// perfil ([`RATES_WAV_NATIVO`]) resampleado a 48 kHz con el
/// resampleador propio (sinc ventaneado Blackman, radio 64
/// muestras de entrada, corte en el Nyquist menor: al subir no se
/// inventa banda y al bajar se filtra el alias). Otros rates se
/// abstienen: no hay resampleo silencioso fuera de perfil.
/// La paridad contra FFmpeg `aresample` se mide en la prueba
/// ignorada de `douno-export`; la referencia matemática (seno
/// conocido) en las pruebas de este módulo.
pub fn read_wav48(p: &Path) -> Result<Pcm> {
    let (f, channels, size, rate) = wav_layout_rates(p, &RATES_WAV_NATIVO)?;
    let mut r = BufReader::new(f);
    let mut samples = Vec::with_capacity((size / 2) as usize);
    let mut buf = [0u8; 8192];
    let mut remain = size;
    while remain > 0 {
        let n = remain.min(buf.len() as u64) as usize;
        r.read_exact(&mut buf[..n])?;
        samples.extend(
            buf[..n]
                .chunks_exact(2)
                .map(|b| i16::from_le_bytes([b[0], b[1]])),
        );
        remain -= n as u64;
    }
    if rate == SR as u32 {
        return Ok(Pcm {
            channels,
            data: samples,
        });
    }
    Ok(resample_a_48000(
        &Pcm {
            channels,
            data: samples,
        },
        rate,
    ))
}

/// Resampleo 44 100 → 48 000 histórico (razón 160/147), byte a
/// byte el de siempre: es el caso particular de
/// [`resample_a_48000`].
pub fn resample_44100_a_48000(pcm: &Pcm) -> Pcm {
    resample_a_48000(pcm, 44_100)
}

/// Resampleo rate→48 000 por canal, sinc ventaneado Blackman de
/// radio 64 muestras de entrada, corte en el Nyquist menor
/// (anti-alias al bajar). Bordes: fuera del archivo se asume
/// silencio (declarado; el transitorio dura el radio del núcleo).
pub fn resample_a_48000(pcm: &Pcm, rate: u32) -> Pcm {
    const RADIO: i64 = 64;
    let canales = pcm.channels as usize;
    let frames_in = pcm.frames();
    let (pp, q) = razon_a_48k(rate);
    let (pp, q) = (pp as usize, q as usize);
    let frames_out = (frames_in * pp + q / 2) / q;
    let mut data = vec![0i16; frames_out * canales];
    // Núcleo por fase: la fracción de entrada de la salida i es
    // (i·q mod p)/p; p fases × 129 coeficientes precomputados.
    let corte = (48_000.0f64 / f64::from(rate)).min(1.0);
    let mut nucleos = vec![[0.0f64; (2 * RADIO + 1) as usize]; pp];
    for (fase, nucleo) in nucleos.iter_mut().enumerate() {
        let frac = fase as f64 / pp as f64;
        let mut suma = 0.0;
        for (j, coef) in nucleo.iter_mut().enumerate() {
            let d = j as f64 - RADIO as f64 - frac;
            let ventana = {
                let x = (d + RADIO as f64) / (2.0 * RADIO as f64);
                if (0.0..=1.0).contains(&x) {
                    0.42 - 0.5 * (2.0 * std::f64::consts::PI * x).cos()
                        + 0.08 * (4.0 * std::f64::consts::PI * x).cos()
                } else {
                    0.0
                }
            };
            let sinc = if d.abs() < 1e-12 {
                corte
            } else {
                (std::f64::consts::PI * corte * d).sin() / (std::f64::consts::PI * d)
            };
            *coef = sinc * ventana;
            suma += *coef;
        }
        // Ganancia unidad en DC por fase: un constante cruza exacto.
        for coef in nucleo.iter_mut() {
            *coef /= suma;
        }
    }
    for i in 0..frames_out {
        let centro = (i * q) / pp;
        let nucleo = &nucleos[(i * q) % pp];
        for c in 0..canales {
            let mut acc = 0.0f64;
            for (j, coef) in nucleo.iter().enumerate() {
                let idx = centro as i64 + j as i64 - RADIO;
                if idx >= 0 && (idx as usize) < frames_in {
                    acc += coef * f64::from(pcm.data[idx as usize * canales + c]);
                }
            }
            data[i * canales + c] = acc.round().clamp(-32768.0, 32767.0) as i16;
        }
    }
    Pcm {
        channels: pcm.channels,
        data,
    }
}

#[cfg(test)]mod tests{use super::*;use std::io::Cursor;
 fn temp(ext:&str)->std::path::PathBuf{std::env::temp_dir().join(format!("native-media-{}-{}.{ext}",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()))}
 #[test]
 fn block_mono_matches_pcm_at_block_boundaries(){
    for channels in [1u16,2]{
        let p=temp("wav");
        let pcm=Pcm{channels,data:(0..8193*usize::from(channels)).map(|i|(i*257) as i16).collect()};
        let mut bytes=Cursor::new(Vec::new());
        write_wav(&mut bytes,&pcm,8193).unwrap();
        let mut bytes=bytes.into_inner();
        std::fs::write(&p,&bytes).unwrap();
        assert_eq!(crate::audio_with(&p,false).unwrap(),read_wav(&p).unwrap().mono());
        bytes.pop();
        std::fs::write(&p,bytes).unwrap();
        assert!(crate::audio_with(&p,false).is_err());
        std::fs::remove_file(p).unwrap();
    }
 }
 #[test]fn wav_roundtrip(){let p=temp("wav");let pcm=Pcm{channels:2,data:vec![100,-100,32767,-32768]};let mut bytes=Cursor::new(Vec::new());write_wav(&mut bytes,&pcm,2).unwrap();std::fs::write(&p,bytes.into_inner()).unwrap();let got=read_wav(&p).unwrap();assert_eq!(got.channels,2);assert_eq!(got.data,pcm.data);std::fs::remove_file(p).unwrap();}
 #[test]fn y4m_index(){let p=temp("y4m");let mut b=b"YUV4MPEG2 W2 H2 F30:1 Ip A1:1 C420jpeg\nFRAME\n".to_vec();b.extend([16,20,30,40,128,128]);b.extend(b"FRAME\n");b.extend([40,30,20,16,128,128]);std::fs::write(&p,b).unwrap();let mut v=Y4m::open(&p).unwrap();assert_eq!(v.duration(),3200);let mut f=Vec::new();v.frame_at(1600,&mut f).unwrap();assert_eq!(f[0],40);drop(v);std::fs::remove_file(p).unwrap();}
 #[test]fn truncated_y4m(){let p=temp("y4m");std::fs::write(&p,b"YUV4MPEG2 W2 H2 F30:1 Ip A1:1 C420jpeg\nFRAME\n123").unwrap();assert!(Y4m::open(&p).is_err());std::fs::remove_file(p).unwrap();}
 #[test]fn resample_constante_exacto_y_longitud(){
    let pcm=Pcm{channels:2,data:vec![12345;44100*2]};
    let out=resample_44100_a_48000(&pcm);
    assert_eq!(out.frames(),48000);
    // Interior exacto (DC ganancia unidad por fase); bordes con
    // silencio asumido declarado.
    assert!(out.data[1000..out.data.len()-1000].iter().all(|&v|v==12345));
 }
 #[test]fn resample_seno_contra_referencia_matematica(){
    // Seno 440 Hz a 44,1 kHz → debe ser el mismo seno a 48 kHz.
    let n=44100usize;
    let pcm=Pcm{channels:1,data:(0..n).map(|i|((2.0*std::f64::consts::PI*440.0*i as f64/44100.0).sin()*0.8*32767.0).round() as i16).collect()};
    let out=resample_44100_a_48000(&pcm);
    assert_eq!(out.frames(),48000);
    let (mut suma,mut max,mut cuenta)=(0.0f64,0.0f64,0usize);
    for i in 480..48000-480{
        let esperado=(2.0*std::f64::consts::PI*440.0*i as f64/48000.0).sin()*0.8*32767.0;
        let dif=(f64::from(out.data[i])-esperado).abs();
        suma+=dif;max=max.max(dif);cuenta+=1;
    }
    let mae=suma/cuenta as f64;
    println!("RESAMPLE 44,1→48 seno 440Hz: MAE={mae:.3} LSB máx={max:.3} LSB");
    assert!(mae<2.0&&max<16.0,"MAE={mae} máx={max}");
    // Seno agudo 15 kHz: dentro de banda, amplitud conservada.
    let pcm=Pcm{channels:1,data:(0..n).map(|i|((2.0*std::f64::consts::PI*15000.0*i as f64/44100.0).sin()*0.8*32767.0).round() as i16).collect()};
    let out=resample_44100_a_48000(&pcm);
    let pico=out.data[480..48000-480].iter().map(|v|v.unsigned_abs()).max().unwrap();
    println!("RESAMPLE seno 15kHz: pico={pico} (esperado ~26214)");
    assert!(pico>25000&&pico<27500,"pico={pico}");
 }
 #[test]fn resample_otros_rates_contra_referencia(){
    // Constante exacto y longitud exacta en cada rate del perfil;
    // seno 440 Hz contra referencia matemática; alias: tono de
    // 30 kHz a 96 kHz debe atenuarse al bajar a 48 kHz.
    for rate in RATES_WAV_NATIVO{
        let pcm=Pcm{channels:2,data:vec![12345;(rate as usize)*2]};
        let out=resample_a_48000(&pcm,rate);
        assert_eq!(out.frames(),48000,"rate {rate}");
        assert!(out.data[2000..94000].iter().all(|&v|v==12345),"constante rate {rate}");
        let n=rate as usize;
        let pcm=Pcm{channels:1,data:(0..n).map(|i|((2.0*std::f64::consts::PI*440.0*i as f64/rate as f64).sin()*0.8*32767.0).round() as i16).collect()};
        let out=resample_a_48000(&pcm,rate);
        let (mut suma,mut cuenta)=(0.0f64,0usize);
        for i in 480..48000-480{
            let esperado=(2.0*std::f64::consts::PI*440.0*i as f64/48000.0).sin()*0.8*32767.0;
            suma+=(f64::from(out.data[i])-esperado).abs();cuenta+=1;
        }
        let mae=suma/cuenta as f64;
        println!("RESAMPLE {rate}→48000 seno 440Hz MAE={mae:.3} LSB");
        assert!(mae<4.0,"rate {rate} MAE={mae}");
    }
    let pcm=Pcm{channels:1,data:(0..96000).map(|i|((2.0*std::f64::consts::PI*30000.0*i as f64/96000.0).sin()*0.8*32767.0).round() as i16).collect()};
    let out=resample_a_48000(&pcm,96000);
    let pico=out.data[480..48000-480].iter().map(|v|v.unsigned_abs()).max().unwrap();
    println!("RESAMPLE alias 30kHz@96k→48k pico={pico} (entrada ~26214)");
    assert!(pico<2621,"alias atenuado >20 dB: pico={pico}");
 }
 #[test]
 fn gris_en_flujo_identico_al_muestreo_historico(){
    // Geometrías: bajo el umbral de filas (H≤36), sobre él y no
    // múltiplos de 96×54. Referencia: muestreo directo del
    // fotograma completo, como hacía `gray` antes del flujo.
    for (w,h) in [(2usize,2usize),(96,54),(128,72),(320,180),(190,106)]{
        let p=temp("y4m");
        let mut b=format!("YUV4MPEG2 W{w} H{h} F30:1 Ip A1:1 C420jpeg\n").into_bytes();
        for i in 0..12usize{
            b.extend(b"FRAME\n");
            b.extend((0..w*h*3/2).map(|j|((j*31+i*17)%251)as u8));
        }
        std::fs::write(&p,&b).unwrap();
        let mut v=Y4m::open(&p).unwrap();
        let mut referencia=Vec::new();
        let mut frame=Vec::new();
        for sample in (0..v.duration()).step_by((SR/5)as usize){
            v.frame_at(sample,&mut frame).unwrap();
            for y in 0..54{for x in 0..96{referencia.push(frame[(y*h/54)*w+x*w/96]);}}
        }
        drop(v);
        assert_eq!(gray(&p).unwrap(),referencia,"{w}x{h}");
        let mut en_flujo=Vec::new();
        let n=gray_streaming(&p,&mut |f|{assert_eq!(f.len(),96*54);en_flujo.extend_from_slice(f);Ok(())}).unwrap();
        assert_eq!(n*96*54,referencia.len());
        assert_eq!(en_flujo,referencia,"{w}x{h} flujo");
        std::fs::remove_file(p).unwrap();
    }
 }
 #[test]
 fn audio_en_flujo_identico_y_acotado(){
    for channels in [1u16,2]{
        let p=temp("wav");
        let pcm=Pcm{channels,data:(0..10_000*usize::from(channels)).map(|i|(i*257)as i16).collect()};
        let mut bytes=Cursor::new(Vec::new());
        write_wav(&mut bytes,&pcm,10_000).unwrap();
        std::fs::write(&p,bytes.into_inner()).unwrap();
        let mut en_flujo=Vec::new();
        let n=wav_mono48_streaming(&p,&mut |b|{assert!(b.len()<=4096);en_flujo.extend_from_slice(b);Ok(())}).unwrap();
        assert_eq!(n,10_000);
        assert_eq!(en_flujo,wav_mono48(&p).unwrap());
        std::fs::remove_file(p).unwrap();
    }
 }
 #[test]
 fn wav_flujo_acceso_aleatorio_identico_a_read_wav48(){
    for channels in [1u16,2]{
        let p=temp("wav");
        let frames=20_000usize;
        let pcm=Pcm{channels,data:(0..frames*usize::from(channels)).map(|i|(((i*131)%60000)as i32-30000)as i16).collect()};
        let mut bytes=Cursor::new(Vec::new());
        write_wav(&mut bytes,&pcm,frames).unwrap();
        std::fs::write(&p,bytes.into_inner()).unwrap();
        let referencia=read_wav48(&p).unwrap();
        let mut flujo=WavFlujo::abrir(&p).unwrap().expect("48 kHz en flujo");
        assert_eq!(flujo.channels,channels);
        assert_eq!(flujo.frames(),frames);
        // Acceso desordenado cruzando bloques de caché (4096).
        for &frame in &[0usize,4095,4096,19_999,8_192,1,12_345,4097]{
            for canal in 0..usize::from(channels){
                assert_eq!(flujo.muestra(frame,canal).unwrap(),referencia.data[frame*usize::from(channels)+canal],"{frame}/{canal}");
            }
        }
        assert_eq!(flujo.muestra(frames+100,0).unwrap(),0);
        std::fs::remove_file(p).unwrap();
    }
 }

 #[test]
 fn conform_10bit_contra_referencia_flotante(){
    // Barrido completo 0..=1023 en luma y croma 4:2:0: la
    // conversión entera debe ser el redondeo exacto de v/4.
    let (w,h)=(64usize,32usize);
    let mut crudo=Vec::new();
    for i in 0..w*h*3/2{crudo.extend_from_slice(&((i%1024)as u16).to_le_bytes());}
    let mut out=Vec::new();
    conformar_a_canonico(PerfilY4m::Extendido420Diez,w,h,&crudo,&mut out).unwrap();
    let mut max=0.0f64;
    for i in 0..w*h*3/2{
        let esperado=((i%1024)as f64/4.0).round().min(255.0);
        max=max.max((f64::from(out[i])-esperado).abs());
    }
    println!("CONFORM 10→8 bit barrido 0..1023: error máx vs v/4 = {max}");
    assert_eq!(max,0.0);
    // Anclas de rango limitado exactas.
    for (v,esperado) in [(64u16,16u8),(940,235),(512,128),(960,240),(0,0),(1023,255)]{
        let mut c=vec![0u8;2*2*3/2*2];
        for i in 0..6{c[2*i..2*i+2].copy_from_slice(&v.to_le_bytes());}
        let mut o=Vec::new();
        conformar_a_canonico(PerfilY4m::Extendido420Diez,2,2,&c,&mut o).unwrap();
        assert!(o.iter().all(|&x|x==esperado),"{v}→{o:?}");
    }
 }
 #[test]
 fn conform_422_contra_referencia_de_siting(){
    // Referencia flotante independiente: croma 4:2:2 co-sitiado a
    // la izquierda/por fila → centrado 4:2:0 interpolando en la
    // posición exacta (horizontal 3/4+1/4, vertical 1/2+1/2).
    for perfil in [PerfilY4m::Extendido422,PerfilY4m::Extendido422Diez]{
        let (w,h)=(32usize,16usize);
        let diez=perfil.diez_bits();
        let maxv=if diez{1023u32}else{255};
        let valor=|i:usize|((i*37+11)%(maxv as usize+1))as u32;
        let mut crudo=Vec::new();
        for i in 0..w*h*2{
            if diez{crudo.extend_from_slice(&(valor(i)as u16).to_le_bytes());}
            else{crudo.push(valor(i)as u8);}
        }
        let mut out=Vec::new();
        conformar_a_canonico(perfil,w,h,&crudo,&mut out).unwrap();
        let escala=if diez{4.0}else{1.0};
        let (cw,ch)=(w/2,h/2);
        let mut max=0.0f64;
        for plano in 0..2{
            let base=w*h+plano*cw*h;
            for y in 0..ch{for x in 0..cw{
                let x1=(x+1).min(cw-1);
                let f=|fila:usize,col:usize|f64::from(valor(base+fila*cw+col));
                let esperado=((0.75*f(2*y,x)+0.25*f(2*y,x1))+(0.75*f(2*y+1,x)+0.25*f(2*y+1,x1)))/2.0/escala;
                let got=f64::from(out[w*h+plano*cw*ch+y*cw+x]);
                max=max.max((got-esperado).abs());
            }}
        }
        println!("CONFORM {perfil:?} croma vs referencia siting: error máx = {max:.3} niveles 8-bit");
        assert!(max<=1.0,"{perfil:?} error {max}");
        // Luma: identidad (8-bit) o v/4 exacto (10-bit).
        for i in 0..w*h{
            assert_eq!(f64::from(out[i]),(f64::from(valor(i))/escala).round().min(255.0));
        }
    }
 }
 #[test]
 fn ida_y_vuelta_perfiles_extendidos_medida(){
    let (w,h)=(32usize,16usize);
    let canonico:Vec<u8>=(0..w*h*3/2).map(|i|((i*53+7)%256)as u8).collect();
    for perfil in PerfilY4m::TODOS{
        let mut expandido=Vec::new();
        expandir_desde_canonico(perfil,w,h,&canonico,&mut expandido).unwrap();
        assert_eq!(expandido.len(),perfil.bytes_fotograma(w,h));
        let mut vuelta=Vec::new();
        conformar_a_canonico(perfil,w,h,&expandido,&mut vuelta).unwrap();
        let max=canonico.iter().zip(&vuelta).map(|(a,b)|a.abs_diff(*b)).max().unwrap();
        println!("IDA/VUELTA canónico→{perfil:?}→canónico: error máx = {max} niveles");
        match perfil{
            PerfilY4m::Base420|PerfilY4m::Extendido420Diez=>assert_eq!(max,0,"{perfil:?} debe ser exacto"),
            _=>assert!(max<=64,"{perfil:?} error de croma acotado: {max}"),
        }
    }
    // 10-bit → canónico → 10-bit: cuantización ≤2 niveles de 10-bit.
    let mut crudo=Vec::new();
    for i in 0..w*h*3/2{crudo.extend_from_slice(&(((i*29)%1024)as u16).to_le_bytes());}
    let mut canon=Vec::new();
    conformar_a_canonico(PerfilY4m::Extendido420Diez,w,h,&crudo,&mut canon).unwrap();
    let mut vuelta=Vec::new();
    expandir_desde_canonico(PerfilY4m::Extendido420Diez,w,h,&canon,&mut vuelta).unwrap();
    let max=(0..w*h*3/2).map(|i|{
        let a=u16::from_le_bytes([crudo[2*i],crudo[2*i+1]]);
        let b=u16::from_le_bytes([vuelta[2*i],vuelta[2*i+1]]);
        a.abs_diff(b)
    }).max().unwrap();
    println!("IDA/VUELTA 10-bit→canónico→10-bit: error máx = {max} niveles de 10-bit");
    assert!(max<=3,"cuantización ≤2 y 3 en el tope 1023 por clamp: {max}");
 }
 #[test]
 fn y4m_extendido_importa_analiza_y_se_abstiene(){
    // Importar + analizar (gris) en cada perfil extendido.
    for perfil in [PerfilY4m::Extendido422,PerfilY4m::Extendido420Diez,PerfilY4m::Extendido422Diez]{
        let (w,h)=(96usize,54usize);
        let p=temp("y4m");
        let mut b=format!("YUV4MPEG2 W{w} H{h} F30:1 Ip A1:1 {}\n",perfil.etiqueta()).into_bytes();
        let canonico:Vec<u8>=(0..w*h*3/2).map(|i|(16+(i*7)%220)as u8).collect();
        let mut crudo=Vec::new();
        expandir_desde_canonico(perfil,w,h,&canonico,&mut crudo).unwrap();
        for _ in 0..3{b.extend(b"FRAME\n");b.extend(&crudo);}
        std::fs::write(&p,&b).unwrap();
        let mut v=Y4m::open(&p).unwrap();
        assert_eq!(v.perfil,perfil);
        assert_eq!(v.frame_count(),3);
        let mut frame=Vec::new();
        v.read_ordinal(0,&mut frame).unwrap();
        assert_eq!(frame.len(),w*h*3/2);
        // Luma exacta en los tres perfiles (expansión v<<2 / copia).
        assert_eq!(&frame[..w*h],&canonico[..w*h],"{perfil:?} luma");
        drop(v);
        let gris=gray(&p).unwrap();
        assert_eq!(gris.len(),96*54);
        assert_eq!(&gris[..],&canonico[..96*54],"{perfil:?} gris=luma");
        std::fs::remove_file(&p).unwrap();
    }
    // Abstenciones declaradas, nombrando el motivo.
    for (cabecera,aguja) in [
        ("YUV4MPEG2 W4 H4 F30:1 Ip A1:1 C444\n","C444"),
        ("YUV4MPEG2 W4 H4 F30:1 Ip A1:1 C420p12\n","C420p12"),
        ("YUV4MPEG2 W4 H4 F30:1 Ip A1:1 Cmono\n","Cmono"),
        ("YUV4MPEG2 W4 H4 F30:1 Ip A1:1 C422p10 XCOLORRANGE=FULL\n","rango completo"),
        ("YUV4MPEG2 W4 H3 F30:1 Ip A1:1 C422\n","unsupported Y4M profile"),
    ]{
        let p=temp("y4m");
        std::fs::write(&p,cabecera).unwrap();
        let e=Y4m::open(&p).err().unwrap().to_string();
        assert!(e.contains(aguja),"{cabecera:?} → {e}");
        std::fs::remove_file(&p).unwrap();
    }
    // Muestra de 10-bit corrupta (>1023): abstención al leer, no
    // reinterpretación como <<6.
    let p=temp("y4m");
    let mut b=b"YUV4MPEG2 W2 H2 F30:1 Ip A1:1 C420p10\nFRAME\n".to_vec();
    for _ in 0..6{b.extend_from_slice(&4000u16.to_le_bytes());}
    std::fs::write(&p,&b).unwrap();
    let mut v=Y4m::open(&p).unwrap();
    let mut frame=Vec::new();
    let e=v.read_ordinal(0,&mut frame).unwrap_err().to_string();
    assert!(e.contains("fuera de rango"),"{e}");
    drop(v);
    std::fs::remove_file(&p).unwrap();
 }
}
