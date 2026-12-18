//! Tests de integración del mock de pagos como participante: lo que contesta a cada mensaje del
//! commit en dos fases y que lo recuerda después de caerse, porque lo anota en su log.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::Duration;

/// Proceso del mock que se termina al salir del scope.
struct MockEnEjecucion {
    /// Proceso hijo del mock.
    hijo: Child,
}

impl Drop for MockEnEjecucion {
    /// Mata el proceso del mock al terminar el test.
    fn drop(&mut self) {
        let _ = self.hijo.kill();
        let _ = self.hijo.wait();
    }
}

/// Ruta de un log nuevo para el test que usa `puerto`.
fn log_nuevo(puerto: u16) -> PathBuf {
    let log = std::env::temp_dir().join(format!("pagos-{puerto}-{}.log", std::process::id()));
    let _ = std::fs::remove_file(&log);
    log
}

/// Levanta el mock en `puerto`, que tiene que estar libre, con ese log y los flags que se le
/// pasen, y espera a que acepte conexiones.
fn levantar_mock(puerto: u16, log: &Path, flags: &[&str]) -> MockEnEjecucion {
    let hijo = Command::new(env!("CARGO_BIN_EXE_mock_pagos"))
        .args(["--puerto", &puerto.to_string()])
        .args(["--log", log.to_str().unwrap()])
        .args(flags)
        .stdout(Stdio::null())
        .spawn()
        .expect("no se pudo lanzar mock_pagos");
    let mock = MockEnEjecucion { hijo };
    for _ in 0..50 {
        if TcpStream::connect(("127.0.0.1", puerto)).is_ok() {
            return mock;
        }
        thread::sleep(Duration::from_millis(100));
    }
    panic!("el mock no abrió el puerto {puerto}");
}

/// Manda una línea por una conexión nueva y devuelve la respuesta.
fn pedir(puerto: u16, linea: &str) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", puerto)).expect("conexión");
    writeln!(stream, "{linea}").expect("envío");
    let mut respuesta = String::new();
    BufReader::new(stream)
        .read_line(&mut respuesta)
        .expect("lectura");
    respuesta.trim().to_string()
}

#[test]
fn prepara_cobra_con_el_commit_y_suelta_con_el_abort() {
    let puerto = 19104;
    let log = log_nuevo(puerto);
    let _mock = levantar_mock(puerto, &log, &[]);
    assert_eq!(pedir(puerto, "PREPARE op-1 1000"), "READY");
    assert_eq!(pedir(puerto, "COMMIT op-1"), "FINISHED");
    assert_eq!(pedir(puerto, "COMMIT op-1"), "FINISHED");
    assert_eq!(pedir(puerto, "PREPARE op-2 2000"), "READY");
    assert_eq!(pedir(puerto, "ABORT op-2"), "FINISHED");
    assert_eq!(pedir(puerto, "ABORT op-2"), "FINISHED");
    // lo que no dijo READY, o ya se abortó, no se cobra
    assert_eq!(pedir(puerto, "COMMIT op-2"), "ERR YA_ABORTADA");
    assert_eq!(pedir(puerto, "COMMIT op-3"), "ERR NO_PREPARADA");
    assert_eq!(pedir(puerto, "PREPARE op-4 mucho"), "ERR MONTO_INVALIDO");
    assert_eq!(pedir(puerto, "PREPARE op-5"), "ERR COMANDO_INVALIDO");
    assert_eq!(
        std::fs::read_to_string(&log).unwrap(),
        "READY op-1 1000\nCOMMIT op-1\nREADY op-2 2000\nABORT op-2\n"
    );
}

#[test]
fn con_rechazo_total_el_prepare_se_rechaza_y_el_abort_igual_termina() {
    let puerto = 19105;
    let log = log_nuevo(puerto);
    let _mock = levantar_mock(puerto, &log, &["--rechazo", "100"]);
    assert_eq!(pedir(puerto, "PREPARE op-1 1000"), "RECHAZADO");
    assert_eq!(pedir(puerto, "PREPARE op-1 1000"), "RECHAZADO");
    assert_eq!(pedir(puerto, "COMMIT op-1"), "ERR NO_PREPARADA");
    assert_eq!(pedir(puerto, "ABORT op-1"), "FINISHED");
}

#[test]
fn despues_de_caerse_recuerda_lo_que_habia_contestado() {
    let puerto = 19106;
    let log = log_nuevo(puerto);
    let mock = levantar_mock(puerto, &log, &[]);
    assert_eq!(pedir(puerto, "PREPARE lista 1000"), "READY");
    assert_eq!(pedir(puerto, "PREPARE cobrada 2000"), "READY");
    assert_eq!(pedir(puerto, "COMMIT cobrada"), "FINISHED");
    drop(mock);

    // vuelve rechazando todo lo nuevo: lo que conteste por estas operaciones sale de su log
    let _mock = levantar_mock(puerto, &log, &["--rechazo", "100"]);
    assert_eq!(pedir(puerto, "PREPARE lista 1000"), "READY");
    assert_eq!(pedir(puerto, "PREPARE cobrada 2000"), "READY");
    assert_eq!(pedir(puerto, "PREPARE nueva 3000"), "RECHAZADO");
    // el COMMIT de la que había dicho READY antes de caerse se hace ahora
    assert_eq!(pedir(puerto, "COMMIT lista"), "FINISHED");
    assert_eq!(pedir(puerto, "COMMIT cobrada"), "FINISHED");
    let anotado = std::fs::read_to_string(&log).unwrap();
    assert_eq!(anotado.matches("COMMIT cobrada").count(), 1, "{anotado}");
    assert_eq!(anotado.matches("COMMIT lista").count(), 1, "{anotado}");
}
