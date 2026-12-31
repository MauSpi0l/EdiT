//! Plugins WASM aislados con intérprete propio: sin imports (sin acceso al
//! host), memoria lineal acotada, fuel por instrucción, traps nombrados y
//! datos intactos si el plugin falla. Subconjunto i32 suficiente para
//! efectos por píxel; lo no soportado se rechaza al cargar, nombrado.
use crate::{Error, Resultado};
use std::collections::HashMap;

const MAX_MODULO: usize = 1024 * 1024;
const MAX_FUNCIONES: usize = 64;
const MAX_PAGINAS: u32 = 64; // 4 MiB de memoria lineal
const MAX_PROFUNDIDAD_LLAMADA: usize = 64;

#[derive(Clone, Debug)]
enum Instr {
    Unreachable,
    Nop,
    Block(bool),
    Loop(bool),
    If(bool),
    Else,
    End,
    Br(u32),
    BrIf(u32),
    Return,
    Call(u32),
    Drop,
    LocalGet(u32),
    LocalSet(u32),
    LocalTee(u32),
    Load(u32),
    Load8U(u32),
    Store(u32),
    Store8(u32),
    Const(i32),
    Eqz,
    Eq,
    Ne,
    LtS,
    LtU,
    GtS,
    GtU,
    LeS,
    LeU,
    GeS,
    GeU,
    Add,
    Sub,
    Mul,
    DivS,
    DivU,
    RemS,
    RemU,
    And,
    Or,
    Xor,
    Shl,
    ShrS,
    ShrU,
}

struct Funcion {
    tipo: usize,
    locales: usize,
    instrs: Vec<Instr>,
    /// pc de inicio de bloque -> (pc de else si hay, pc de end)
    saltos: HashMap<usize, (Option<usize>, usize)>,
    /// pc de else -> pc de end
    else_a_end: HashMap<usize, usize>,
}

pub struct PluginWasm {
    tipos: Vec<(usize, usize)>, // (params, resultados)
    funciones: Vec<Funcion>,
    paginas: u32,
    entrada: usize,
}

#[derive(Clone, Debug)]
pub struct InformeWasm {
    pub instrucciones: u64,
    pub retorno: i32,
}

struct Lector<'a> {
    datos: &'a [u8],
    pos: usize,
}
impl<'a> Lector<'a> {
    fn byte(&mut self) -> Resultado<u8> {
        let b = *self
            .datos
            .get(self.pos)
            .ok_or_else(|| Error("WASM truncado".into()))?;
        self.pos += 1;
        Ok(b)
    }
    fn leb_u(&mut self) -> Resultado<u64> {
        let mut resultado: u64 = 0;
        let mut desplazamiento = 0;
        loop {
            let b = self.byte()?;
            resultado |= ((b & 0x7f) as u64) << desplazamiento;
            if b & 0x80 == 0 {
                return Ok(resultado);
            }
            desplazamiento += 7;
            if desplazamiento > 63 {
                return Err(Error("LEB128 demasiado largo".into()));
            }
        }
    }
    fn leb_s(&mut self) -> Resultado<i64> {
        let mut resultado: i64 = 0;
        let mut desplazamiento = 0;
        loop {
            let b = self.byte()?;
            resultado |= ((b & 0x7f) as i64) << desplazamiento;
            desplazamiento += 7;
            if b & 0x80 == 0 {
                if desplazamiento < 64 && (b & 0x40) != 0 {
                    resultado |= -1i64 << desplazamiento;
                }
                return Ok(resultado);
            }
            if desplazamiento > 63 {
                return Err(Error("LEB128 demasiado largo".into()));
            }
        }
    }
    fn nombre(&mut self) -> Resultado<String> {
        let longitud = self.leb_u()? as usize;
        if longitud > 4096 || self.pos + longitud > self.datos.len() {
            return Err(Error("nombre WASM fuera de rango".into()));
        }
        let texto = std::str::from_utf8(&self.datos[self.pos..self.pos + longitud])
            .map_err(|_| Error("nombre WASM no UTF-8".into()))?
            .to_string();
        self.pos += longitud;
        Ok(texto)
    }
}

fn decodificar(cuerpo: &[u8]) -> Resultado<Vec<Instr>> {
    let mut lector = Lector {
        datos: cuerpo,
        pos: 0,
    };
    let mut instrs = vec![];
    while lector.pos < cuerpo.len() {
        let opcode = lector.byte()?;
        let instr = match opcode {
            0x00 => Instr::Unreachable,
            0x01 => Instr::Nop,
            0x02 | 0x03 | 0x04 => {
                let tipo_bloque = lector.leb_s()?;
                let resultado = match tipo_bloque {
                    -64 => false, // 0x40 vacío
                    -1 => true,   // 0x7f i32
                    otro => return Err(Error(format!("tipo de bloque WASM no soportado: {otro}"))),
                };
                match opcode {
                    0x02 => Instr::Block(resultado),
                    0x03 => Instr::Loop(resultado),
                    _ => Instr::If(resultado),
                }
            }
            0x05 => Instr::Else,
            0x0b => Instr::End,
            0x0c => Instr::Br(lector.leb_u()? as u32),
            0x0d => Instr::BrIf(lector.leb_u()? as u32),
            0x0f => Instr::Return,
            0x10 => Instr::Call(lector.leb_u()? as u32),
            0x1a => Instr::Drop,
            0x20 => Instr::LocalGet(lector.leb_u()? as u32),
            0x21 => Instr::LocalSet(lector.leb_u()? as u32),
            0x22 => Instr::LocalTee(lector.leb_u()? as u32),
            0x28 => {
                let _alineacion = lector.leb_u()?;
                Instr::Load(lector.leb_u()? as u32)
            }
            0x2c => {
                let _alineacion = lector.leb_u()?;
                Instr::Load8U(lector.leb_u()? as u32)
            }
            0x36 => {
                let _alineacion = lector.leb_u()?;
                Instr::Store(lector.leb_u()? as u32)
            }
            0x3a => {
                let _alineacion = lector.leb_u()?;
                Instr::Store8(lector.leb_u()? as u32)
            }
            0x41 => Instr::Const(lector.leb_s()? as i32),
            0x45 => Instr::Eqz,
            0x46 => Instr::Eq,
            0x47 => Instr::Ne,
            0x48 => Instr::LtS,
            0x49 => Instr::LtU,
            0x4a => Instr::GtS,
            0x4b => Instr::GtU,
            0x4c => Instr::LeS,
            0x4d => Instr::LeU,
            0x4e => Instr::GeS,
            0x4f => Instr::GeU,
            0x6a => Instr::Add,
            0x6b => Instr::Sub,
            0x6c => Instr::Mul,
            0x6d => Instr::DivS,
            0x6e => Instr::DivU,
            0x6f => Instr::RemS,
            0x70 => Instr::RemU,
            0x71 => Instr::And,
            0x72 => Instr::Or,
            0x73 => Instr::Xor,
            0x74 => Instr::Shl,
            0x75 => Instr::ShrS,
            0x76 => Instr::ShrU,
            otro => {
                return Err(Error(format!(
                    "opcode WASM no soportado: 0x{otro:02x} (subconjunto i32)"
                )));
            }
        };
        instrs.push(instr);
        if instrs.len() > 1_000_000 {
            return Err(Error("función WASM demasiado grande".into()));
        }
    }
    Ok(instrs)
}

fn emparejar(
    instrs: &[Instr],
) -> Resultado<(
    HashMap<usize, (Option<usize>, usize)>,
    HashMap<usize, usize>,
)> {
    let mut saltos = HashMap::new();
    let mut else_a_end = HashMap::new();
    let mut pila: Vec<(usize, Option<usize>)> = vec![];
    for (pc, instr) in instrs.iter().enumerate() {
        match instr {
            Instr::Block(_) | Instr::Loop(_) | Instr::If(_) => pila.push((pc, None)),
            Instr::Else => {
                let (inicio, else_pc) = pila
                    .last_mut()
                    .ok_or_else(|| Error("else sin if en WASM".into()))?;
                if else_pc.is_some() {
                    return Err(Error("else duplicado en WASM".into()));
                }
                *else_pc = Some(pc);
                let _ = inicio;
            }
            Instr::End => {
                if let Some((inicio, else_pc)) = pila.pop() {
                    if let Some(e) = else_pc {
                        else_a_end.insert(e, pc);
                    }
                    saltos.insert(inicio, (else_pc, pc));
                } else if pc != instrs.len() - 1 {
                    return Err(Error("end WASM fuera de sitio".into()));
                }
            }
            Instr::Br(profundidad) | Instr::BrIf(profundidad) => {
                if *profundidad as usize > pila.len() {
                    return Err(Error("br WASM fuera de rango".into()));
                }
            }
            _ => {}
        }
    }
    if !pila.is_empty() {
        return Err(Error("bloques WASM sin cerrar".into()));
    }
    Ok((saltos, else_a_end))
}

impl PluginWasm {
    /// Carga y valida. Contrato: exporta `procesar(i32,i32)->i32` y una
    /// memoria lineal; cualquier import se rechaza (aislamiento).
    pub fn cargar(modulo: &[u8]) -> Resultado<Self> {
        if modulo.len() > MAX_MODULO {
            return Err(Error("módulo WASM demasiado grande".into()));
        }
        if modulo.len() < 8 || &modulo[0..4] != b"\0asm" || &modulo[4..8] != [1, 0, 0, 0] {
            return Err(Error("cabecera WASM inválida".into()));
        }
        let mut lector = Lector {
            datos: modulo,
            pos: 8,
        };
        let mut tipos: Vec<(usize, usize)> = vec![];
        let mut tipos_funcion: Vec<usize> = vec![];
        let mut paginas: u32 = 0;
        let mut exportaciones: Vec<(String, u8, u32)> = vec![];
        let mut cuerpos: Vec<(usize, Vec<Instr>)> = vec![];
        while lector.pos < modulo.len() {
            let id = lector.byte()?;
            let tamano = lector.leb_u()? as usize;
            if lector.pos + tamano > modulo.len() {
                return Err(Error("sección WASM truncada".into()));
            }
            let seccion = &modulo[lector.pos..lector.pos + tamano];
            lector.pos += tamano;
            let mut s = Lector {
                datos: seccion,
                pos: 0,
            };
            match id {
                1 => {
                    let n = s.leb_u()? as usize;
                    for _ in 0..n {
                        if s.byte()? != 0x60 {
                            return Err(Error("tipo WASM no función".into()));
                        }
                        let params = s.leb_u()? as usize;
                        for _ in 0..params {
                            if s.byte()? != 0x7f {
                                return Err(Error("solo parámetros i32 en plugins WASM".into()));
                            }
                        }
                        let resultados = s.leb_u()? as usize;
                        for _ in 0..resultados {
                            if s.byte()? != 0x7f {
                                return Err(Error("solo resultados i32 en plugins WASM".into()));
                            }
                        }
                        tipos.push((params, resultados));
                    }
                }
                2 => {
                    let n = s.leb_u()?;
                    if n > 0 {
                        return Err(Error(format!(
                            "plugin WASM con {n} imports rechazado: aislamiento sin acceso al host"
                        )));
                    }
                }
                3 => {
                    let n = s.leb_u()? as usize;
                    if n > MAX_FUNCIONES {
                        return Err(Error("demasiadas funciones WASM".into()));
                    }
                    for _ in 0..n {
                        tipos_funcion.push(s.leb_u()? as usize);
                    }
                }
                5 => {
                    let n = s.leb_u()? as usize;
                    if n != 1 {
                        return Err(Error("plugin WASM debe declarar 1 memoria".into()));
                    }
                    let banderas = s.leb_u()?;
                    paginas = s.leb_u()? as u32;
                    if banderas & 1 != 0 {
                        let _maximo = s.leb_u()?;
                    }
                    if paginas == 0 || paginas > MAX_PAGINAS {
                        return Err(Error(format!(
                            "memoria WASM fuera de rango: {paginas} páginas (máx {MAX_PAGINAS})"
                        )));
                    }
                }
                7 => {
                    let n = s.leb_u()? as usize;
                    for _ in 0..n {
                        let nombre = s.nombre()?;
                        let clase = s.byte()?;
                        let indice = s.leb_u()? as u32;
                        exportaciones.push((nombre, clase, indice));
                    }
                }
                10 => {
                    let n = s.leb_u()? as usize;
                    for _ in 0..n {
                        let tamano_cuerpo = s.leb_u()? as usize;
                        if s.pos + tamano_cuerpo > seccion.len() {
                            return Err(Error("cuerpo WASM truncado".into()));
                        }
                        let cuerpo = &seccion[s.pos..s.pos + tamano_cuerpo];
                        s.pos += tamano_cuerpo;
                        let mut c = Lector {
                            datos: cuerpo,
                            pos: 0,
                        };
                        let grupos = c.leb_u()? as usize;
                        let mut locales = 0usize;
                        for _ in 0..grupos {
                            let cuenta = c.leb_u()? as usize;
                            if c.byte()? != 0x7f {
                                return Err(Error("solo locales i32 en plugins WASM".into()));
                            }
                            locales += cuenta;
                            if locales > 1024 {
                                return Err(Error("demasiados locales WASM".into()));
                            }
                        }
                        let instrs = decodificar(&cuerpo[c.pos..])?;
                        cuerpos.push((locales, instrs));
                    }
                }
                // Secciones personalizadas (0) se ignoran; el resto no
                // soportado se rechaza nombrado si aparece con contenido.
                0 => {}
                otro => {
                    return Err(Error(format!(
                        "sección WASM no soportada: {otro} (subconjunto aislado)"
                    )));
                }
            }
        }
        if tipos_funcion.len() != cuerpos.len() || cuerpos.is_empty() {
            return Err(Error("funciones/código WASM no cuadran".into()));
        }
        if paginas == 0 {
            return Err(Error("plugin WASM sin memoria lineal".into()));
        }
        let entrada = exportaciones
            .iter()
            .find(|(nombre, clase, _)| nombre == "procesar" && *clase == 0)
            .map(|(_, _, indice)| *indice as usize)
            .ok_or_else(|| Error("plugin WASM sin export procesar".into()))?;
        if entrada >= cuerpos.len() {
            return Err(Error("export procesar fuera de rango".into()));
        }
        let mut funciones = vec![];
        for (i, (locales, instrs)) in cuerpos.into_iter().enumerate() {
            let tipo = *tipos_funcion
                .get(i)
                .ok_or_else(|| Error("tipo de función ausente".into()))?;
            let (params, _) = *tipos
                .get(tipo)
                .ok_or_else(|| Error("tipo WASM fuera de rango".into()))?;
            for instr in &instrs {
                match instr {
                    Instr::LocalGet(l) | Instr::LocalSet(l) | Instr::LocalTee(l) => {
                        if *l as usize >= params + locales {
                            return Err(Error("local WASM fuera de rango".into()));
                        }
                    }
                    Instr::Call(f) => {
                        if *f as usize >= tipos_funcion.len() {
                            return Err(Error("call WASM fuera de rango".into()));
                        }
                    }
                    _ => {}
                }
            }
            let (saltos, else_a_end) = emparejar(&instrs)?;
            funciones.push(Funcion {
                tipo,
                locales,
                instrs,
                saltos,
                else_a_end,
            });
        }
        let (params, resultados) = tipos[funciones[entrada].tipo];
        if params != 2 || resultados != 1 {
            return Err(Error(
                "procesar debe ser (i32,i32)->i32 en plugins WASM".into(),
            ));
        }
        Ok(PluginWasm {
            tipos,
            funciones,
            paginas,
            entrada,
        })
    }

    /// Capacidad de la memoria lineal declarada por el módulo, en
    /// bytes: el contrato de bandas de la entrega se acota a esto.
    pub fn capacidad_memoria(&self) -> usize {
        self.paginas as usize * 65536
    }

    /// Ejecuta `procesar(0, len)` sobre una copia en memoria lineal.
    /// Si hay trap o se agota el fuel, `datos` queda intacto.
    pub fn procesar(&self, datos: &mut [u8], fuel: u64) -> Resultado<InformeWasm> {
        let capacidad = self.paginas as usize * 65536;
        if datos.len() > capacidad {
            return Err(Error(format!(
                "datos {} B superan la memoria WASM de {capacidad} B",
                datos.len()
            )));
        }
        let mut memoria = vec![0u8; capacidad];
        memoria[..datos.len()].copy_from_slice(datos);
        let mut estado = Estado {
            fuel,
            instrucciones: 0,
        };
        let retorno = self.llamar(
            self.entrada,
            &[0, datos.len() as i32],
            &mut memoria,
            &mut estado,
            0,
        )?;
        datos.copy_from_slice(&memoria[..datos.len()]);
        Ok(InformeWasm {
            instrucciones: estado.instrucciones,
            retorno,
        })
    }

    fn llamar(
        &self,
        indice: usize,
        args: &[i32],
        memoria: &mut [u8],
        estado: &mut Estado,
        profundidad: usize,
    ) -> Resultado<i32> {
        if profundidad > MAX_PROFUNDIDAD_LLAMADA {
            return Err(Error("trap WASM: profundidad de llamada".into()));
        }
        let funcion = &self.funciones[indice];
        let (params, resultados) = self.tipos[funcion.tipo];
        if args.len() != params {
            return Err(Error("trap WASM: aridad".into()));
        }
        let mut locales = vec![0i32; params + funcion.locales];
        locales[..params].copy_from_slice(args);
        let mut pila: Vec<i32> = vec![];
        #[derive(Clone, Copy, PartialEq)]
        enum Clase {
            Bloque,
            Bucle,
            Si,
        }
        struct Etiqueta {
            clase: Clase,
            resultado: bool,
            altura: usize,
            inicio: usize,
            fin: usize,
        }
        let mut etiquetas: Vec<Etiqueta> = vec![];
        let mut pc = 0usize;
        let sacar = |pila: &mut Vec<i32>| -> Resultado<i32> {
            pila.pop()
                .ok_or_else(|| Error("trap WASM: pila vacía".into()))
        };
        while pc < funcion.instrs.len() {
            if estado.fuel == 0 {
                return Err(Error("trap WASM: fuel agotado".into()));
            }
            estado.fuel -= 1;
            estado.instrucciones += 1;
            let instr = &funcion.instrs[pc];
            match instr {
                Instr::Unreachable => return Err(Error("trap WASM: unreachable".into())),
                Instr::Nop => pc += 1,
                Instr::Block(resultado) | Instr::Loop(resultado) | Instr::If(resultado) => {
                    let (else_pc, fin) = funcion
                        .saltos
                        .get(&pc)
                        .copied()
                        .ok_or_else(|| Error("bloque WASM sin emparejar".into()))?;
                    let clase = match instr {
                        Instr::Block(_) => Clase::Bloque,
                        Instr::Loop(_) => Clase::Bucle,
                        _ => Clase::Si,
                    };
                    if clase == Clase::Si {
                        let condicion = sacar(&mut pila)?;
                        if condicion == 0 {
                            match else_pc {
                                Some(e) => {
                                    etiquetas.push(Etiqueta {
                                        clase,
                                        resultado: *resultado,
                                        altura: pila.len(),
                                        inicio: pc,
                                        fin,
                                    });
                                    pc = e + 1;
                                }
                                None => pc = fin + 1,
                            }
                            continue;
                        }
                    }
                    etiquetas.push(Etiqueta {
                        clase,
                        resultado: *resultado,
                        altura: pila.len(),
                        inicio: pc,
                        fin,
                    });
                    pc += 1;
                }
                Instr::Else => {
                    let fin = funcion
                        .else_a_end
                        .get(&pc)
                        .copied()
                        .ok_or_else(|| Error("else WASM sin emparejar".into()))?;
                    etiquetas.pop();
                    pc = fin + 1;
                }
                Instr::End => {
                    if etiquetas.pop().is_none() {
                        // End final de la función.
                        break;
                    }
                    pc += 1;
                }
                Instr::Br(profundidad_salto) | Instr::BrIf(profundidad_salto) => {
                    let saltar = match instr {
                        Instr::BrIf(_) => sacar(&mut pila)? != 0,
                        _ => true,
                    };
                    if !saltar {
                        pc += 1;
                        continue;
                    }
                    let profundidad_salto = *profundidad_salto as usize;
                    if profundidad_salto >= etiquetas.len() {
                        // Salto fuera de la función = return.
                        break;
                    }
                    let destino = etiquetas.len() - 1 - profundidad_salto;
                    let etiqueta = &etiquetas[destino];
                    let (clase, resultado, altura, inicio, fin) = (
                        etiqueta.clase,
                        etiqueta.resultado,
                        etiqueta.altura,
                        etiqueta.inicio,
                        etiqueta.fin,
                    );
                    let valor = if resultado && clase != Clase::Bucle {
                        Some(sacar(&mut pila)?)
                    } else {
                        None
                    };
                    pila.truncate(altura);
                    if let Some(v) = valor {
                        pila.push(v);
                    }
                    if clase == Clase::Bucle {
                        etiquetas.truncate(destino + 1);
                        pc = inicio + 1;
                    } else {
                        etiquetas.truncate(destino);
                        pc = fin + 1;
                    }
                }
                Instr::Return => break,
                Instr::Call(f) => {
                    let (params_llamada, resultados_llamada) =
                        self.tipos[self.funciones[*f as usize].tipo];
                    let mut args_llamada = vec![0i32; params_llamada];
                    for i in (0..params_llamada).rev() {
                        args_llamada[i] = sacar(&mut pila)?;
                    }
                    let retorno =
                        self.llamar(*f as usize, &args_llamada, memoria, estado, profundidad + 1)?;
                    if resultados_llamada == 1 {
                        pila.push(retorno);
                    } else if resultados_llamada > 1 {
                        return Err(Error("trap WASM: multi-resultado no soportado".into()));
                    }
                    pc += 1;
                }
                Instr::Drop => {
                    sacar(&mut pila)?;
                    pc += 1;
                }
                Instr::LocalGet(l) => {
                    pila.push(locales[*l as usize]);
                    pc += 1;
                }
                Instr::LocalSet(l) => {
                    locales[*l as usize] = sacar(&mut pila)?;
                    pc += 1;
                }
                Instr::LocalTee(l) => {
                    let v = *pila
                        .last()
                        .ok_or_else(|| Error("trap WASM: pila vacía".into()))?;
                    locales[*l as usize] = v;
                    pc += 1;
                }
                Instr::Load(desplazamiento) | Instr::Load8U(desplazamiento) => {
                    let direccion = sacar(&mut pila)? as u32 as usize + *desplazamiento as usize;
                    let valor = match instr {
                        Instr::Load(_) => {
                            let bytes = memoria
                                .get(direccion..direccion + 4)
                                .ok_or_else(|| Error("trap WASM: memoria fuera de rango".into()))?;
                            i32::from_le_bytes(bytes.try_into().unwrap())
                        }
                        _ => *memoria
                            .get(direccion)
                            .ok_or_else(|| Error("trap WASM: memoria fuera de rango".into()))?
                            as i32,
                    };
                    pila.push(valor);
                    pc += 1;
                }
                Instr::Store(desplazamiento) | Instr::Store8(desplazamiento) => {
                    let valor = sacar(&mut pila)?;
                    let direccion = sacar(&mut pila)? as u32 as usize + *desplazamiento as usize;
                    match instr {
                        Instr::Store(_) => {
                            let destino = memoria
                                .get_mut(direccion..direccion + 4)
                                .ok_or_else(|| Error("trap WASM: memoria fuera de rango".into()))?;
                            destino.copy_from_slice(&valor.to_le_bytes());
                        }
                        _ => {
                            let destino = memoria
                                .get_mut(direccion)
                                .ok_or_else(|| Error("trap WASM: memoria fuera de rango".into()))?;
                            *destino = valor as u8;
                        }
                    }
                    pc += 1;
                }
                Instr::Const(v) => {
                    pila.push(*v);
                    pc += 1;
                }
                Instr::Eqz => {
                    let a = sacar(&mut pila)?;
                    pila.push((a == 0) as i32);
                    pc += 1;
                }
                _ => {
                    let b = sacar(&mut pila)?;
                    let a = sacar(&mut pila)?;
                    let valor = match instr {
                        Instr::Eq => (a == b) as i32,
                        Instr::Ne => (a != b) as i32,
                        Instr::LtS => (a < b) as i32,
                        Instr::LtU => ((a as u32) < (b as u32)) as i32,
                        Instr::GtS => (a > b) as i32,
                        Instr::GtU => ((a as u32) > (b as u32)) as i32,
                        Instr::LeS => (a <= b) as i32,
                        Instr::LeU => ((a as u32) <= (b as u32)) as i32,
                        Instr::GeS => (a >= b) as i32,
                        Instr::GeU => ((a as u32) >= (b as u32)) as i32,
                        Instr::Add => a.wrapping_add(b),
                        Instr::Sub => a.wrapping_sub(b),
                        Instr::Mul => a.wrapping_mul(b),
                        Instr::DivS => {
                            if b == 0 || (a == i32::MIN && b == -1) {
                                return Err(Error("trap WASM: división".into()));
                            }
                            a / b
                        }
                        Instr::DivU => {
                            if b == 0 {
                                return Err(Error("trap WASM: división".into()));
                            }
                            ((a as u32) / (b as u32)) as i32
                        }
                        Instr::RemS => {
                            if b == 0 {
                                return Err(Error("trap WASM: división".into()));
                            }
                            if a == i32::MIN && b == -1 { 0 } else { a % b }
                        }
                        Instr::RemU => {
                            if b == 0 {
                                return Err(Error("trap WASM: división".into()));
                            }
                            ((a as u32) % (b as u32)) as i32
                        }
                        Instr::And => a & b,
                        Instr::Or => a | b,
                        Instr::Xor => a ^ b,
                        Instr::Shl => a.wrapping_shl(b as u32),
                        Instr::ShrS => a.wrapping_shr(b as u32),
                        Instr::ShrU => ((a as u32).wrapping_shr(b as u32)) as i32,
                        _ => unreachable!("instrucción binaria"),
                    };
                    pila.push(valor);
                    pc += 1;
                }
            }
        }
        if resultados == 1 {
            pila.pop()
                .ok_or_else(|| Error("trap WASM: sin resultado".into()))
        } else {
            Ok(0)
        }
    }
}

struct Estado {
    fuel: u64,
    instrucciones: u64,
}

/// Módulo de ejemplo ensamblado a mano (invierte bytes en memoria lineal),
/// para bancos y pruebas sin toolchain WASM externo.
pub fn modulo_inversor_ejemplo() -> Vec<u8> {
    fn leb_u(mut v: u64) -> Vec<u8> {
        let mut salida = vec![];
        loop {
            let mut b = (v & 0x7f) as u8;
            v >>= 7;
            if v != 0 {
                b |= 0x80;
            }
            salida.push(b);
            if v == 0 {
                break;
            }
        }
        salida
    }
    fn seccion(id: u8, contenido: &[u8]) -> Vec<u8> {
        let mut s = vec![id];
        s.extend(leb_u(contenido.len() as u64));
        s.extend_from_slice(contenido);
        s
    }
    fn nombre(s: &str) -> Vec<u8> {
        let mut v = leb_u(s.len() as u64);
        v.extend_from_slice(s.as_bytes());
        v
    }
    let mut m = vec![0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00];
    m.extend(seccion(1, &[1, 0x60, 2, 0x7f, 0x7f, 1, 0x7f]));
    m.extend(seccion(3, &[1, 0]));
    m.extend(seccion(5, &[1, 0x00, 8]));
    let mut exp = vec![2];
    exp.extend(nombre("memory"));
    exp.extend([2, 0]);
    exp.extend(nombre("procesar"));
    exp.extend([0, 0]);
    m.extend(seccion(7, &exp));
    let mut cuerpo: Vec<u8> = vec![1, 1, 0x7f];
    cuerpo.extend([
        0x02, 0x40, 0x03, 0x40, 0x20, 0x02, 0x20, 0x01, 0x4e, 0x0d, 0x01, 0x20, 0x00, 0x20, 0x02,
        0x6a, 0x20, 0x00, 0x20, 0x02, 0x6a, 0x2c, 0x00, 0x00, 0x41, 0x7f, 0x73, 0x3a, 0x00, 0x00,
        0x20, 0x02, 0x41, 0x01, 0x6a, 0x21, 0x02, 0x0c, 0x00, 0x0b, 0x0b, 0x41, 0x00, 0x0b,
    ]);
    let mut codigo = vec![1];
    codigo.extend(leb_u(cuerpo.len() as u64));
    codigo.extend(cuerpo);
    m.extend(seccion(10, &codigo));
    m
}
