//! Tests de integración: un mensaje repetido bajo concurrencia recibe siempre la misma
//! respuesta, y de muchos `COMMIT` de la misma operación uno solo cobra.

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

/// Levanta el mock en `puerto`, que tiene que estar libre, con ese log y ese porcentaje de
/// rechazo, y espera a que acepte conexiones.
fn levantar_mock(puerto: u16, log: &Path, rechazo: u32) -> MockEnEjecucion {
    let hijo = Command::new(env!("CARGO_BIN_EXE_mock_pagos"))
        .args(["--puerto", &puerto.to_string()])
        .args(["--rechazo", &rechazo.to_string()])
        .args(["--log", log.to_str().unwrap()])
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

/// Abre una conexión y manda `veces` veces la misma línea, devolviendo las respuestas.
fn repetir(puerto: u16, linea: &str, veces: usize) -> Vec<String> {
    let mut stream = TcpStream::connect(("127.0.0.1", puerto)).expect("conexión");
    let mut lector = BufReader::new(stream.try_clone().expect("clonar stream"));
    let mut respuestas = Vec::new();
    for _ in 0..veces {
        writeln!(stream, "{linea}").expect("envío");
        let mut respuesta = String::new();
        lector.read_line(&mut respuesta).expect("lectura");
        respuestas.push(respuesta.trim().to_string());
    }
    respuestas
}

/// Manda la misma línea 20 veces desde cada uno de 50 hilos y junta las 1000 respuestas.
fn desde_muchos_hilos(puerto: u16, linea: &'static str) -> Vec<String> {
    let hilos: Vec<_> = (0..50)
        .map(|_| thread::spawn(move || repetir(puerto, linea, 20)))
        .collect();
    hilos
        .into_iter()
        .flat_map(|hilo| hilo.join().expect("hilo"))
        .collect()
}

/// Muchos hilos preparando la misma operación reciben todos la misma respuesta, sea cual sea.
#[test]
fn el_mismo_prepare_desde_muchos_hilos_da_una_sola_respuesta() {
    let puerto = 19101;
    let _mock = levantar_mock(puerto, &log_nuevo(puerto), 50);
    let todas = desde_muchos_hilos(puerto, "PREPARE opConcurrente 1000");
    assert_eq!(todas.len(), 1000);
    assert!(
        todas[0] == "READY" || todas[0] == "RECHAZADO",
        "respuesta inesperada: {}",
        todas[0]
    );
    assert!(
        todas.iter().all(|respuesta| respuesta == &todas[0]),
        "se recibieron respuestas distintas para la misma operación"
    );
}

/// De muchos `COMMIT` de la misma operación, todos reciben `FINISHED` y uno solo cobra.
#[test]
fn el_mismo_commit_desde_muchos_hilos_cobra_una_sola_vez() {
    let puerto = 19103;
    let log = log_nuevo(puerto);
    let _mock = levantar_mock(puerto, &log, 0);
    assert_eq!(repetir(puerto, "PREPARE opConcurrente 1000", 1), ["READY"]);
    let todas = desde_muchos_hilos(puerto, "COMMIT opConcurrente");
    assert_eq!(todas.len(), 1000);
    assert!(todas.iter().all(|respuesta| respuesta == "FINISHED"));
    // cada cobro es una línea del log del mock
    let anotado = std::fs::read_to_string(&log).unwrap();
    assert_eq!(
        anotado, "READY opConcurrente 1000\nCOMMIT opConcurrente\n",
        "la operación se cobró más de una vez"
    );
}
