//! Superficie de lanzamiento: el binario declara su versión y su ayuda
//! sin abrir la interfaz ni exigir medios externos.

fn cli(args: &[&str]) -> std::process::Output {
    std::process::Command::new(env!("CARGO_BIN_EXE_douno-studio"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn version_sale_del_paquete_y_no_es_un_error() {
    for flag in ["--version", "-V"] {
        let out = cli(&[flag]);
        assert!(out.status.success(), "{flag}: {:?}", out.status);
        assert_eq!(
            String::from_utf8(out.stdout).unwrap(),
            format!("douno-studio {}\n", env!("CARGO_PKG_VERSION"))
        );
        assert!(out.stderr.is_empty(), "{flag} escribió en stderr");
    }
}

#[test]
fn ayuda_anuncia_version_y_gui() {
    let out = cli(&["--help"]);
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("douno-studio --version"), "{text}");
    assert!(text.contains("douno-studio gui"), "{text}");
}

#[test]
fn version_con_argumentos_extra_no_se_acepta_en_silencio() {
    let out = cli(&["--version", "extra"]);
    assert!(!out.status.success());
}
