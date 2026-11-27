//! El verificador que usa el IDE conserva el contrato JSON de la CLI.

use std::process::Command;

use jonesy_core::{entrega, sesion::EstadoExamen, Proyecto};
use jonesy_telemetry::{Cadena, TelemetryEvent};

#[test]
fn verifica_en_json_un_paquete_confirmado() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("main.c"), "int main(void) { return 0; }\n").unwrap();
    let mut cadena = Cadena::default();
    let inicio = cadena.sellar(
        TelemetryEvent::SessionStart {
            user: "ana".into(),
            exam_mode: true,
        },
        1,
    );
    let fin = cadena.sellar(
        TelemetryEvent::SessionEnd {
            reason: "entrega".into(),
        },
        2,
    );
    let bitacora = format!("{inicio}\n{fin}\n");
    let (paquete, _) = entrega::registrar(
        &Proyecto::abrir(dir.path()),
        &EstadoExamen::default(),
        bitacora.as_bytes(),
        None,
        1_700_000_000,
    )
    .unwrap();

    let salida = Command::new(env!("CARGO_BIN_EXE_jonesy"))
        .arg("verificar")
        .arg(&paquete.ruta)
        .arg("--json")
        .output()
        .unwrap();
    assert!(salida.status.success(), "{:?}", salida);
    let informe: serde_json::Value = serde_json::from_slice(&salida.stdout).unwrap();
    assert_eq!(informe["schema_version"], "1.0.0");
    assert_eq!(informe["herramienta"], "jonesy");
    assert_eq!(informe["comando"], "verificar");
    assert_eq!(informe["ok"], true);
    assert_eq!(informe["sha256"], paquete.sha256);
    assert_eq!(informe["chequeos"].as_array().unwrap().len(), 5);
}
