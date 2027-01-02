//! Plan de certificación GPU NVIDIA/AMD/Intel. Sin hardware en este entorno
//! el estado es NOT_MEASURED nombrado: jamás se certifica desde CI ni desde CPU.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Estado {
    NotMeasured,
    Medido,
}

impl Estado {
    pub fn nombre(&self) -> &'static str {
        match self {
            Estado::NotMeasured => "NOT_MEASURED",
            Estado::Medido => "MEDIDO",
        }
    }
}

#[derive(Clone, Debug)]
pub struct PlanVendor {
    pub vendor: &'static str,
    /// API gráfica a certificar en ese vendor (Vulkan/DX12/Metal).
    pub api: &'static str,
    pub estado: Estado,
    pub motivo: String,
    pub requisitos: Vec<&'static str>,
    pub pasos: Vec<&'static str>,
    pub criterios: Vec<&'static str>,
}

/// ¿Hay algún dispositivo GPU accesible en este entorno?
pub fn hay_gpu() -> bool {
    std::path::Path::new("/dev/dri").exists()
        || std::env::var_os("CUDA_VISIBLE_DEVICES").is_some_and(|v| !v.is_empty())
}

fn plan(vendor: &'static str, api: &'static str, requisitos: Vec<&'static str>) -> PlanVendor {
    let estado = if hay_gpu() {
        // Aunque hubiera /dev/dri, este paquete no ejecuta kernels: sigue
        // NOT_MEASURED hasta correr la batería en la máquina física.
        Estado::NotMeasured
    } else {
        Estado::NotMeasured
    };
    PlanVendor {
        vendor,
        api,
        estado,
        motivo: format!(
            "NOT_MEASURED: sin batería GPU ejecutada en este entorno \
             (/dev/dri {}, CUDA_VISIBLE_DEVICES {}); la certificación exige \
             máquina física con el adaptador {api}, no CI ni emulación CPU",
            if hay_gpu() { "presente" } else { "ausente" },
            if std::env::var_os("CUDA_VISIBLE_DEVICES").is_some_and(|v| !v.is_empty()) {
                "presente"
            } else {
                "ausente"
            }
        ),
        requisitos,
        pasos: vec![
            "Identificar adaptador, driver y API (wgpu/Vulkan/DX12) y registrarlos en el parte",
            "Paridad numérica GPU vs CPU del grafo residente fusionado: error máximo por operación (blends 12/12, LUT 65^3, color lineal)",
            "Latencia p50/p95/p99 por frame 1080p/4K/8K con grafo residente (subidas/bajadas contadas, sin copias ocultas)",
            "Memoria VRAM pico y comportamiento al agotarla: degradación declarada a CPU, nunca pérdida silenciosa",
            "Equivalencia preview GPU vs export CPU: SSIM y hash a igual resolución",
            "Estabilidad: 8 h de timeline multipista heterogéneo, scrub y reproducción sin fugas de VRAM/RAM",
            "HDR/HLG y 10 bits en monitor físico; recuperación tras reset de driver (TDR) sin perder el diario",
        ],
        criterios: vec![
            "Error numérico máximo <= 1e-5 frente a CPU en el grafo fusionado",
            "p99 de frame dentro del presupuesto del perfil (60 fps: 16.7 ms) en la resolución certificada",
            "Cero copias CPU<->GPU no contadas; residencia demostrada por contadores",
            "Sin fugas: VRAM/RAM estables tras calentamiento en la sesión de 8 h",
            "Abstención nombrada si el adaptador no cumple: ruta CPU completa, backend oculto",
        ],
    }
}

pub fn planes_gpu() -> Vec<PlanVendor> {
    vec![
        plan(
            "NVIDIA",
            "Vulkan/DX12",
            vec![
                "GPU NVIDIA física (serie RTX o equivalente) con driver WHQL registrado",
                "Windows 11 y Linux con Vulkan; anotar versión de driver y de wgpu",
            ],
        ),
        plan(
            "AMD",
            "Vulkan/DX12",
            vec![
                "GPU AMD física (serie RX o APU RDNA) con driver Adrenalin registrado",
                "Windows 11 y Linux (Mesa/RADV) con Vulkan; anotar versiones",
            ],
        ),
        plan(
            "Intel",
            "Vulkan/DX12",
            vec![
                "GPU Intel física (Arc o iGPU Iris Xe) con driver registrado",
                "Windows 11 y Linux (Mesa/ANV) con Vulkan; anotar versiones",
            ],
        ),
        plan(
            "Apple",
            "Metal",
            vec![
                "Mac físico Apple Silicon (M-series) con macOS y versión de Metal registrados",
                "Memoria unificada: presupuesto desde vm_stat/sysctl, no VRAM separada",
            ],
        ),
    ]
}
