//! Tests de integración del mock de mail como participante del commit en dos fases: guarda el
//! mail con el `PREPARE`, lo envía una sola vez con el `COMMIT`, lo descarta con el `ABORT` y lo
//! recuerda después de caerse.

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
    /// Mata el proceso del mock si el test termina sin haberlo cerrado.
    fn drop(&mut self) {
        let _ = self.hijo.kill();
        let _ = self.hijo.wait();
    }
}

/// Ruta de un log nuevo para el test que usa `puerto`.
fn log_nuevo(puerto: u16) -> PathBuf {
    let log = std::env::temp_dir().join(format!("mail-{puerto}-{}.log", std::process::id()));
    let _ = std::fs::remove_file(&log);
    log
}

/// Levanta el mock sin fallas en `puerto`, que tiene que estar libre, con ese log, y espera a
/// que acepte conexiones.
fn levantar_mock(puerto: u16, log: &Path) -> MockEnEjecucion {
    let hijo = Command::new(env!("CARGO_BIN_EXE_mock_mail"))
        .args(["--puerto", &puerto.to_string()])
        .args(["--log", log.to_str().unwrap()])
        .stdout(Stdio::null())
        .spawn()
        .expect("no se pudo lanzar mock_mail");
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

/// Manda una línea por una conexión nueva y devuelve la respuesta.
fn pedir(puerto: u16, linea: &str) -> String {
    repetir(puerto, linea, 1).remove(0)
}

/// Muchos hilos mandando el `COMMIT` de la misma operación producen un único envío.
#[test]
fn el_mismo_commit_desde_muchos_hilos_envia_una_sola_vez() {
    let puerto = 19102;
    let log = log_nuevo(puerto);
    let _mock = levantar_mock(puerto, &log);
    assert_eq!(
        pedir(puerto, "PREPARE opConcurrente a@b.com 7-0-0-1 7-0-0-2"),
        "READY"
    );
    let hilos: Vec<_> = (0..50)
        .map(|_| thread::spawn(move || repetir(puerto, "COMMIT opConcurrente", 10)))
        .collect();
    for hilo in hilos {
        let respuestas = hilo.join().expect("hilo");
        assert!(respuestas.iter().all(|respuesta| respuesta == "FINISHED"));
    }
    // cada envío es una línea del log del mock
    assert_eq!(
        std::fs::read_to_string(&log).unwrap(),
        "READY opConcurrente a@b.com 7-0-0-1 7-0-0-2\nCOMMIT opConcurrente\n",
        "el mail se envió más de una vez"
    );
}

#[test]
fn rechaza_una_direccion_que_no_sirve_y_descarta_el_mail_con_el_abort() {
    let puerto = 19107;
    let log = log_nuevo(puerto);
    let _mock = levantar_mock(puerto, &log);
    assert_eq!(
        pedir(puerto, "PREPARE op-1 sin-arroba 7-0-0-1"),
        "RECHAZADO"
    );
    assert_eq!(pedir(puerto, "COMMIT op-1"), "ERR NO_PREPARADA");
    assert_eq!(pedir(puerto, "ABORT op-1"), "FINISHED");
    assert_eq!(pedir(puerto, "PREPARE op-2 ana@mail.com 8-0-0-1"), "READY");
    assert_eq!(pedir(puerto, "ABORT op-2"), "FINISHED");
    assert_eq!(pedir(puerto, "COMMIT op-2"), "ERR YA_ABORTADA");
    // un PREPARE sin entradas no es un mensaje válido
    assert_eq!(
        pedir(puerto, "PREPARE op-3 ana@mail.com"),
        "ERR COMANDO_INVALIDO"
    );
    assert_eq!(
        std::fs::read_to_string(&log).unwrap(),
        "RECHAZADO op-1 sin-arroba 7-0-0-1\nABORT op-1\nREADY op-2 ana@mail.com 8-0-0-1\nABORT op-2\n"
    );
}

#[test]
fn despues_de_caerse_envia_el_mail_que_habia_guardado() {
    let puerto = 19108;
    let log = log_nuevo(puerto);
    let mock = levantar_mock(puerto, &log);
    assert_eq!(
        pedir(puerto, "PREPARE op-1 ana@mail.com 9-0-0-1 9-0-0-2"),
        "READY"
    );
    drop(mock);

    let _mock = levantar_mock(puerto, &log);
    assert_eq!(pedir(puerto, "COMMIT op-1"), "FINISHED");
    assert_eq!(pedir(puerto, "COMMIT op-1"), "FINISHED");
    assert_eq!(
        std::fs::read_to_string(&log).unwrap(),
        "READY op-1 ana@mail.com 9-0-0-1 9-0-0-2\nCOMMIT op-1\n"
    );
}
