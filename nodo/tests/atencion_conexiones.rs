//! Test de integración de la atención de clientes: un nodo real como proceso y muchas
//! conexiones abiertas a la vez. Todas tienen que responder, también las que llegaron cuando las
//! otras ya estaban abiertas y ociosas, y el nodo no puede gastar un hilo por cada una.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

/// Conexiones simultáneas.
const CONEXIONES: usize = 300;

/// Nodo único en un proceso aparte, que se mata al terminar aunque el test falle.
struct NodoSolo {
    /// El proceso del nodo.
    hijo: Child,
    /// Directorio temporal con la configuración y el log.
    directorio: PathBuf,
    /// Dirección para clientes.
    direccion: String,
}

impl NodoSolo {
    /// Lanza un nodo que es el único del cluster.
    fn levantar(puerto_nodos: u16, puerto_clientes: u16) -> NodoSolo {
        let directorio =
            std::env::temp_dir().join(format!("atencion-{}-{puerto_clientes}", std::process::id()));
        fs::create_dir_all(&directorio).unwrap();
        fs::write(
            directorio.join("nodos.txt"),
            format!("1 127.0.0.1:{puerto_nodos} 127.0.0.1:{puerto_clientes}\n"),
        )
        .unwrap();
        fs::write(directorio.join("eventos.txt"), "1 Final 10x10\n").unwrap();
        let hijo = Command::new(env!("CARGO_BIN_EXE_nodo"))
            .args(["--id", "1"])
            .args(["--config", directorio.join("nodos.txt").to_str().unwrap()])
            .args([
                "--eventos",
                directorio.join("eventos.txt").to_str().unwrap(),
            ])
            .args(["--log", directorio.join("nodo.log").to_str().unwrap()])
            .args(["--latido-ms", "50", "--latidos-perdidos", "3"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("no se pudo lanzar el nodo");
        NodoSolo {
            hijo,
            directorio,
            direccion: format!("127.0.0.1:{puerto_clientes}"),
        }
    }

    /// Cuántos hilos tiene el proceso del nodo, o `None` si no se puede averiguar.
    fn hilos(&self) -> Option<usize> {
        let pid = self.hijo.id();
        if let Ok(estado) = fs::read_to_string(format!("/proc/{pid}/status")) {
            // Linux
            return estado
                .lines()
                .find_map(|linea| linea.strip_prefix("Threads:"))
                .and_then(|cantidad| cantidad.trim().parse().ok());
        }
        // macOS: una línea por hilo, después del encabezado
        let salida = Command::new("ps")
            .args(["-M", "-p", &pid.to_string()])
            .output()
            .ok()?;
        let lineas = String::from_utf8_lossy(&salida.stdout).lines().count();
        lineas.checked_sub(1).filter(|hilos| *hilos > 0)
    }
}

impl Drop for NodoSolo {
    fn drop(&mut self) {
        let _ = self.hijo.kill();
        let _ = self.hijo.wait();
        let _ = fs::remove_dir_all(&self.directorio);
    }
}

/// Conexión de cliente que manda una línea y lee una.
struct Cliente {
    /// Mitad de escritura.
    escritura: TcpStream,
    /// Mitad de lectura.
    lectura: BufReader<TcpStream>,
}

impl Cliente {
    /// Conecta, reintentando mientras el nodo arranca.
    fn conectar(direccion: &str) -> Cliente {
        let limite = Instant::now() + Duration::from_secs(15);
        loop {
            match TcpStream::connect(direccion) {
                Ok(stream) => {
                    stream
                        .set_read_timeout(Some(Duration::from_secs(10)))
                        .unwrap();
                    return Cliente {
                        escritura: stream.try_clone().unwrap(),
                        lectura: BufReader::new(stream),
                    };
                }
                Err(e) if Instant::now() < limite => {
                    let _ = e;
                    thread::sleep(Duration::from_millis(50));
                }
                Err(e) => panic!("no se pudo conectar a {direccion}: {e}"),
            }
        }
    }

    /// Manda un comando y devuelve la respuesta sin el salto de línea.
    fn pedir(&mut self, linea: &str) -> String {
        writeln!(self.escritura, "{linea}").unwrap();
        let mut respuesta = String::new();
        self.lectura.read_line(&mut respuesta).unwrap();
        respuesta.trim().to_string()
    }
}

/// Espera a que el nodo sea líder, que es cuando responde `OK` a `PING`.
fn esperar_lider(direccion: &str) {
    let limite = Instant::now() + Duration::from_secs(15);
    let mut cliente = Cliente::conectar(direccion);
    while cliente.pedir("PING") != "OK" {
        assert!(Instant::now() < limite, "el nodo no llegó a ser líder");
        thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn con_muchas_conexiones_abiertas_todas_responden() {
    let nodo = NodoSolo::levantar(21001, 22001);
    esperar_lider(&nodo.direccion);

    let mut clientes: Vec<Cliente> = (0..CONEXIONES)
        .map(|_| Cliente::conectar(&nodo.direccion))
        .collect();
    // todas siguen abiertas: ahora cada una pide algo, en orden inverso al de apertura
    for cliente in clientes.iter_mut().rev() {
        assert_eq!(cliente.pedir("PING"), "OK");
        assert!(cliente.pedir("EVENTOS").starts_with("OK EVENTOS 1 "));
    }
    // una escritura también pasa, con las demás todavía abiertas
    assert!(
        clientes[0]
            .pedir("RESERVAR ped-1 1 2")
            .starts_with("OK RESERVA ")
    );
}

#[test]
fn las_conexiones_abiertas_no_le_cuestan_un_hilo_cada_una() {
    let nodo = NodoSolo::levantar(21002, 22002);
    esperar_lider(&nodo.direccion);
    let Some(antes) = nodo.hilos() else {
        // sin forma de contar los hilos del proceso en este sistema no hay nada que comparar
        return;
    };

    let mut clientes: Vec<Cliente> = (0..CONEXIONES)
        .map(|_| Cliente::conectar(&nodo.direccion))
        .collect();
    for cliente in clientes.iter_mut() {
        assert_eq!(cliente.pedir("PING"), "OK");
    }
    let despues = nodo.hilos().unwrap();
    // atender la red es esperar: cada conexión es una tarea del runtime, que reparte todas
    // entre unos pocos hilos. Con un hilo por conexión habría trescientos más
    assert!(
        despues <= antes + 8,
        "el nodo pasó de {antes} a {despues} hilos al abrir {CONEXIONES} conexiones"
    );
}
