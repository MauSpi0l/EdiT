//! Local preset-only narration. No sample input, profile extraction or speaker imitation.
use super::*;
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Voice {
    Windows,
    Kal,
    Slt,
    Awb,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Narration {
    pub text: String,
    pub voice: Voice,
    pub speed: u16,
}
impl Default for Narration {
    fn default() -> Self {
        Self {
            text: String::new(),
            voice: if cfg!(windows) {
                Voice::Windows
            } else {
                Voice::Slt
            },
            speed: 100,
        }
    }
}
fn has_flite(filters: &[u8]) -> bool {
    String::from_utf8_lossy(filters)
        .lines()
        .any(|line| line.split_whitespace().nth(1) == Some("flite"))
}

impl Narration {
    pub fn generate(&self, j: &Path, revision: u64, r: &Runner) -> Result<commands::View> {
        if self.text.trim().is_empty()
            || self.text.len() > 4096
            || self.text.contains('\0')
            || !(85..=115).contains(&self.speed)
        {
            return Err("Revisa el texto y la velocidad de narración".into());
        }
        if commands::status(j)?.revision != revision {
            return Err("Recarga el montaje".into());
        }
        let root = j.join("generated-voice");
        fs::create_dir_all(&root)?;
        let temp = Temp::new(&root)?;
        fs::write(temp.0.join("input.txt"), self.text.as_bytes())?;
        let mut args = vec![];
        let voice = match self.voice {
            Voice::Windows => {
                if !cfg!(windows) {
                    return Err("Esta voz requiere Windows".into());
                }
                // Fixed program, plain text passed only through a file, never through command syntax.
                let exe = PathBuf::from(env::var_os("SystemRoot").ok_or("Falta SystemRoot")?)
                    .join("System32/WindowsPowerShell/v1.0/powershell.exe");
                let script = r#"$ErrorActionPreference='Stop'
 Add-Type -AssemblyName System.Speech
 $v=New-Object System.Speech.Synthesis.SpeechSynthesizer
 try {
 $dir=(Get-Location).Path
 $v.SetOutputToWaveFile([IO.Path]::Combine($dir,'voice.wav'))
 $v.Speak([IO.File]::ReadAllText([IO.Path]::Combine($dir,'input.txt')))
 [IO.File]::WriteAllText([IO.Path]::Combine($dir,'name.txt'),$v.Voice.Name)
 } finally { $v.Dispose() }"#;
                r.run(
                    &strpath(&exe)?,
                    &ss(&["-NoProfile", "-NonInteractive", "-Command", script]),
                    Some(&temp.0),
                )?;
                args.extend(ss(&["-i", "voice.wav"]));
                fs::read_to_string(temp.0.join("name.txt"))?
            }
            preset => {
                // Query the configured binary only on explicit Flite requests.
                // Never substitute a different speaker in an authored narration.
                let (filters, _) = r.ff(ss(&["-filters"]), Some(&temp.0), false)?;
                if !has_flite(&filters) {
                    let advice = if cfg!(windows) {
                        "Selecciona Voz del sistema o usa FFmpeg con libflite."
                    } else {
                        "Usa FFmpeg con libflite para generar la narración."
                    };
                    return Err(err(format!("FFmpeg no incluye el filtro flite. {advice}")));
                }
                let name = format!("{preset:?}").to_ascii_lowercase();
                args.extend(ss(&[
                    "-f",
                    "lavfi",
                    "-i",
                    &format!("flite=textfile=input.txt:voice={name}"),
                ]));
                name
            }
        };
        args.extend(ss(&[
            "-af",
            &format!(
                "atempo={:.2},aresample=48000,apad=pad_len=1599",
                self.speed as f32 / 100.
            ),
            "-ar",
            "48000",
            "-ac",
            "2",
            "-c:a",
            "pcm_s24le",
            "generated.wav",
        ]));
        r.ff(args, Some(&temp.0), false).map_err(|e| {
            err(format!(
                "No se pudo sintetizar. Revisa el proveedor local de voz. {e}"
            ))
        })?;
        let wav = temp.0.join("generated.wav");
        let sha = hash(&wav)?;
        let provenance = json!({"schema":1,"generated":true,"preset":self,"resolved_voice":voice,"sha256":sha,"cloned":false,"seed":null});
        let name = key(&provenance)?;
        let dest = root.join(format!("{name}.wav"));
        let receipt = root.join(format!("{name}.json"));
        if !receipt.exists() {
            save_new(&receipt, &provenance)?;
        }
        if !dest.exists() {
            fs::hard_link(wav, &dest)?;
        }
        if hash(&dest)? != sha
            || serde_json::from_reader::<_, Value>(File::open(receipt)?)? != provenance
        {
            return Err("Se modificó la narración o su registro".into());
        }
        let (view, _) = assistant_edit::batch(j, revision, &[dest], 90, r)?;
        Ok(view)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adv75_detects_only_an_installed_flite_filter() {
        assert!(has_flite(b"Filters:\r\n ... flite |->A Synthesize voice\r\n"));
        assert!(!has_flite(b" ... sine |->A Generate tone\n"));
        assert!(!has_flite(b" ... other A->A Mentions flite in description"));
    }
}
