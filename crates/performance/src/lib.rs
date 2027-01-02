//! Conservative budgets; no changes to project or export resolution.
use serde::Serialize;
#[derive(Clone,Debug,Serialize)]pub struct Policy{pub logical_threads:usize,pub available_mib:Option<u64>,pub worker_threads:usize,pub preview_max_side:u32,pub cache_mib:u64,pub proxy_mib:u64,pub reason:&'static str}
pub fn available_mib()->Option<u64>{#[cfg(target_os="linux")]{let s=std::fs::read_to_string("/proc/meminfo").ok()?;let host=s.lines().find(|l|l.starts_with("MemAvailable:"))?.split_whitespace().nth(1)?.parse::<u64>().ok()?/1024;let cg=std::fs::read_to_string("/sys/fs/cgroup/memory.max").ok().and_then(|s|s.trim().parse::<u64>().ok());let current=std::fs::read_to_string("/sys/fs/cgroup/memory.current").ok().and_then(|s|s.trim().parse::<u64>().ok());return Some(match(cg,current){(Some(a),Some(b))=>host.min(a.saturating_sub(b)/1048576),_=>host});}#[cfg(target_os="windows")]{let o=std::process::Command::new("powershell.exe").args(["-NoProfile","-NonInteractive","-Command","(Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory"]).output().ok()?;if !o.status.success(){return None}return Some(String::from_utf8_lossy(&o.stdout).trim().parse::<u64>().ok()?/1024);}#[cfg(target_os="macos")]{let o=std::process::Command::new("vm_stat").output().ok()?;if !o.status.success(){return None}return parse_vm_stat_mib(&String::from_utf8_lossy(&o.stdout));}#[allow(unreachable_code)]None}

/// RAM total en MiB (Linux `MemTotal` acotado por cgroup si es finito;
/// Windows `TotalVisibleMemorySize`; macOS `sysctl hw.memsize`).
/// `None` = NOT_MEASURED en esta plataforma, nunca estimado.
pub fn total_mib() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let s = std::fs::read_to_string("/proc/meminfo").ok()?;
        let host = parse_meminfo_mib(&s, "MemTotal:")?;
        let cg = std::fs::read_to_string("/sys/fs/cgroup/memory.max")
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok());
        return Some(match cg {
            Some(bytes) => host.min(bytes / 1_048_576),
            None => host,
        });
    }
    #[cfg(target_os = "windows")]
    {
        let o = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command",
                   "(Get-CimInstance Win32_OperatingSystem).TotalVisibleMemorySize"])
            .output().ok()?;
        if !o.status.success() { return None; }
        return Some(String::from_utf8_lossy(&o.stdout).trim().parse::<u64>().ok()? / 1024);
    }
    #[cfg(target_os = "macos")]
    {
        let o = std::process::Command::new("sysctl").args(["-n", "hw.memsize"]).output().ok()?;
        if !o.status.success() { return None; }
        return Some(String::from_utf8_lossy(&o.stdout).trim().parse::<u64>().ok()? / 1_048_576);
    }
    #[allow(unreachable_code)]
    None
}

/// Valor KiB de una clave de `/proc/meminfo`, en MiB.
pub fn parse_meminfo_mib(texto: &str, clave: &str) -> Option<u64> {
    texto.lines().find(|l| l.starts_with(clave))?
        .split_whitespace().nth(1)?.parse::<u64>().ok().map(|kib| kib / 1024)
}

/// Disponible macOS desde `vm_stat`: páginas libres + inactivas +
/// especulativas (reutilizables sin swap), por tamaño de página de la
/// cabecera. Sin cabecera legible: `None` (NOT_MEASURED).
pub fn parse_vm_stat_mib(texto: &str) -> Option<u64> {
    let cabecera = texto.lines().next()?;
    let pagina: u64 = cabecera.split("page size of ").nth(1)?
        .split_whitespace().next()?.parse().ok()?;
    let paginas = |clave: &str| -> Option<u64> {
        texto.lines().find(|l| l.starts_with(clave))?
            .rsplit(':').next()?.trim().trim_end_matches('.').parse().ok()
    };
    let total = paginas("Pages free")?
        .checked_add(paginas("Pages inactive")?)?
        .checked_add(paginas("Pages speculative")?)?;
    Some(total.checked_mul(pagina)? / 1_048_576)
}

#[cfg(test)]
mod memoria_tests {
    use super::*;
    #[test]
    fn parsers_memoria_linux_y_macos() {
        let meminfo = "MemTotal:        8189768 kB\nMemAvailable:    1169152 kB\n";
        assert_eq!(parse_meminfo_mib(meminfo, "MemTotal:"), Some(7997));
        assert_eq!(parse_meminfo_mib(meminfo, "MemAvailable:"), Some(1141));
        assert_eq!(parse_meminfo_mib(meminfo, "SwapTotal:"), None);
        let vm = "Mach Virtual Memory Statistics: (page size of 16384 bytes)\n\
                  Pages free:                              100000.\n\
                  Pages active:                            200000.\n\
                  Pages inactive:                           50000.\n\
                  Pages speculative:                        10000.\n";
        assert_eq!(parse_vm_stat_mib(vm), Some(2500));
        assert_eq!(parse_vm_stat_mib("basura"), None);
        #[cfg(target_os = "linux")]
        {
            assert!(total_mib().unwrap() > 0);
            assert!(available_mib().unwrap() <= total_mib().unwrap());
        }
    }
}
pub fn choose(threads:usize,ram:Option<u64>)->Policy{let n=threads.max(1);let m=ram.unwrap_or(1024);let(side,cache,proxy,reason)=if m<1024||n<=2{(320,32,512,"constrained")}else if m<4096||n<=4{(480,96,1024,"balanced")}else{(960,256,2048,"roomy")};Policy{logical_threads:n,available_mib:ram,worker_threads:(n.saturating_sub(1)).clamp(1,8).min((m/512).max(1)as usize),preview_max_side:side,cache_mib:cache,proxy_mib:proxy,reason}}
impl Policy{/// Hysteresis: change preview tier after sustained observations, never export.
 pub fn adapt_preview(&mut self,frame_ms:f64,target_ms:f64,consecutive:u32){if !frame_ms.is_finite()||!target_ms.is_finite()||target_ms<=0.{return}if consecutive>=8&&frame_ms>target_ms*1.2{self.preview_max_side=match self.preview_max_side{961.. =>960,641.. =>640,481.. =>480,321.. =>320,_=>self.preview_max_side};}else if consecutive>=90&&frame_ms<target_ms*0.55{let cap=choose(self.logical_threads,self.available_mib).preview_max_side;if self.preview_max_side<cap{self.preview_max_side=(self.preview_max_side+160).min(cap);}}}}
/// Política usada por el estudio. Comparte la curva de memoria libre
/// y la histéresis física sin abrir otra cola ni elevar los topes de A/V.
pub fn detect() -> Policy {
    use std::sync::{LazyLock, Mutex};
    static SENSOR: LazyLock<Mutex<fisico::MuestreadorMemoria>> =
        LazyLock::new(|| Mutex::new(fisico::MuestreadorMemoria::nuevo()));
    let n = std::thread::available_parallelism().map(|v| v.get()).unwrap_or(1);
    let Some(m) = fisico::leer_memoria_libre() else {
        return choose(n, available_mib());
    };
    let mut policy = choose(n, Some(m.disponible_mib));
    let mut sensor = SENSOR.lock().unwrap_or_else(|e| e.into_inner());
    sensor.observar(m);
    if let Some(p) = sensor.presupuesto_dinamico(n) {
        policy.worker_threads = policy.worker_threads.min(p.hilos);
        policy.cache_mib = policy.cache_mib.min(p.cache_mib);
    }
    policy
}
#[cfg(test)]mod tests{use super::*;#[test]fn constrained(){let p=choose(2,Some(512));assert_eq!(p.worker_threads,1);assert_eq!(p.preview_max_side,320);}#[test]fn hysteresis(){let mut p=choose(8,Some(8192));p.adapt_preview(100.,33.,8);assert_eq!(p.preview_max_side,640);p.adapt_preview(10.,33.,90);assert_eq!(p.preview_max_side,800);}}

/// Measured EWMA and consecutive pressure counters. Recommendation only; caller chooses whether to rebuild preview.
#[derive(Clone,Debug,Serialize)]pub struct Governor{pub policy:Policy,pub ewma_ms:Option<f64>,pub slow:u32,pub fast:u32,pub observations:u64}
impl Governor{pub fn new(policy:Policy)->Self{Self{policy,ewma_ms:None,slow:0,fast:0,observations:0}}pub fn observe(&mut self,ms:f64,target:f64){if !ms.is_finite()||ms<0.||!target.is_finite()||target<=0.{return}let ew=self.ewma_ms.map_or(ms,|old|old*0.85+ms*0.15);self.ewma_ms=Some(ew);self.observations+=1;if ew>target*1.2{self.slow=self.slow.saturating_add(1);self.fast=0;}else if ew<target*0.55{self.fast=self.fast.saturating_add(1);self.slow=0;}else{self.fast=0;self.slow=0;}let old=self.policy.preview_max_side;self.policy.adapt_preview(ew,target,self.slow.max(self.fast));if old!=self.policy.preview_max_side{self.fast=0;self.slow=0;}}}
#[cfg(test)]mod governor_tests{use super::*;#[test]fn sustained(){let mut g=Governor::new(choose(8,Some(8192)));for _ in 0..7{g.observe(100.,33.);}assert_eq!(g.policy.preview_max_side,960);g.observe(100.,33.);assert_eq!(g.policy.preview_max_side,640);}}

pub mod planificador;

/// Presupuesto VRAM: caché LRU, tiles ante OOM, recibo NOT_MEASURED.
pub mod vram;

/// Planificación por dependencias, pool persistente asíncrono,
/// ejecución de grafos, pool de búferes zero-copy y banco p95/p99.
pub mod ejecutor;
/// Caché multinivel L1/L2 y memoria GPU adaptativa (NOT_MEASURED
/// sin GPU física).
pub mod memoria;
/// IR del proyecto: optimización de redundantes, fusión de kernels,
/// shaders WGSL especializados, planificación predictiva y precarga
/// especulativa.
pub mod ir;
/// Telemetría CPU/GPU y bancos reproducibles FPS/latencia/consumo.
pub mod telemetria;

/// IR+optimización paquete D: racional/Bézier/IK, event sourcing,
/// plugins WASM y banco reproducible (NOT_MEASURED ajeno).
pub mod ir_optimizacion;

/// IR unificado: conecta `ir` e `ir_optimizacion` con nodos tipados
/// por dominio, hash de contenido estable y equivalencia preview/export.
pub mod ir_unificado;

/// Orquestación adaptativa hardware/RAM/Pareto sin degradar calidad final.
pub mod adaptativo;

/// Telemetría física: memoria libre real FFI con histéresis,
/// Apple/Metal, kernels SIMD medidos, cola transversal
/// color/VFX/audio/render y Pareto RAPL o NOT_MEASURED.
/// Unificado con `adaptativo`/`telemetria` (presupuesto continuo,
/// dominancia y backpressure compartidos, sin duplicar).
pub mod fisico;

/// Planificador transversal de producción: GrafoUnificado +
/// sensor físico + Roofline/Pareto/SIMD medido + ColaTransversal
/// (color/VFX/audio/render) para preview y export.
pub mod produccion;

/// Compilador audiovisual fase 4: lazy + CSE + fusión de kernels +
/// teselas/SIMD + Roofline/selección de motor + memo caché por
/// contenido con invalidación granular sobre el IR unificado.
pub mod compilador;
