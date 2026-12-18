//! Tests de integración del servidor: levantan el binario con cada estrategia y le hablan por
//! TCP desde muchas conexiones a la vez, como lo harían los molinetes.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::Duration;

/// Proceso del servidor que se termina al salir del scope.
struct ServidorEnEjecucion {
    /// Proceso hijo del servidor.
    hijo: Child,
}

impl Drop for ServidorEnEjecucion {
    /// Mata el proceso del servidor al terminar el test.
    fn drop(&mut self) {
        let _ = self.hijo.kill();
        let _ = self.hijo.wait();
    }
}

/// Levanta el servidor en `puerto`, que tiene que estar libre, con la estrategia dada y las
/// entradas `e0` a `e99`, y espera a que acepte conexiones.
fn levantar_servidor(puerto: u16, estrategia: &str) -> ServidorEnEjecucion {
    let hijo = Command::new(env!("CARGO_BIN_EXE_validacion_ingreso"))
        .args(["--puerto", &puerto.to_string()])
        .args(["--estrategia", estrategia])
        .args(["--entradas", "100"])
        .args(["--particiones", "8"])
        .stdout(Stdio::null())
        .spawn()
        .expect("no se pudo lanzar validacion_ingreso");
    let servidor = ServidorEnEjecucion { hijo };
    for _ in 0..50 {
        if TcpStream::connect(("127.0.0.1", puerto)).is_ok() {
            return servidor;
        }
        thread::sleep(Duration::from_millis(100));
    }
    panic!("el servidor no abrió el puerto {puerto}");
}

/// Abre una conexión, manda las líneas de a una y devuelve las respuestas en orden.
fn pedir(puerto: u16, lineas: &[String]) -> Vec<String> {
    let mut stream = TcpStream::connect(("127.0.0.1", puerto)).expect("conexión");
    let mut lector = BufReader::new(stream.try_clone().expect("clonar stream"));
    let mut respuestas = Vec::new();
    for linea in lineas {
        writeln!(stream, "{linea}").expect("envío");
        let mut respuesta = String::new();
        lector.read_line(&mut respuesta).expect("lectura");
        respuestas.push(respuesta.trim().to_string());
    }
    respuestas
}

/// Desde 20 conexiones a la vez se validan las 100 entradas: cada una se acepta una sola vez y
/// las demás validaciones contestan que ya se usó. Después contesta bien una entrada que no
/// existe y un comando que no es del protocolo.
fn verificar(puerto: u16, estrategia: &str) {
    let _servidor = levantar_servidor(puerto, estrategia);
    let lineas: Vec<String> = (0..100).map(|i| format!("VALIDAR e{i}")).collect();
    let conexiones: Vec<_> = (0..20)
        .map(|_| {
            let lineas = lineas.clone();
            thread::spawn(move || pedir(puerto, &lineas))
        })
        .collect();
    let respuestas: Vec<String> = conexiones
        .into_iter()
        .flat_map(|conexion| conexion.join().expect("hilo"))
        .collect();
    assert_eq!(respuestas.len(), 2000);
    assert_eq!(respuestas.iter().filter(|r| *r == "OK").count(), 100);
    assert!(
        respuestas
            .iter()
            .all(|r| r == "OK" || r == "ERR ENTRADA_YA_USADA")
    );
    let otras = pedir(
        puerto,
        &["VALIDAR no-existe".to_string(), "HOLA".to_string()],
    );
    assert_eq!(otras, ["ERR ENTRADA_INEXISTENTE", "ERR COMANDO_INVALIDO"]);
}

/// El servidor con el lock global acepta cada entrada una sola vez.
#[test]
fn el_servidor_con_lock_global_acepta_una_sola_vez() {
    verificar(19109, "global");
}

/// El servidor con el mapa particionado acepta cada entrada una sola vez.
#[test]
fn el_servidor_particionado_acepta_una_sola_vez() {
    verificar(19110, "particionado");
}

/// El servidor con un actor por puerta acepta cada entrada una sola vez.
#[test]
fn el_servidor_con_actores_acepta_una_sola_vez() {
    verificar(19111, "actores");
}
