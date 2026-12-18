//! Tres nodos como procesos reales, con puertos propios de cada test, y un cliente que sigue al
//! líder como lo haría un comprador.

use nodo::estado_reserva::EstadoReserva;
use nodo::respuesta::Respuesta;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

/// Período del latido: con tres latidos perdidos, un nodo se da por caído a los 300 ms.
const LATIDO_MS: u64 = 100;
/// Tiempo máximo que un cliente insiste con un mismo pedido.
const PACIENCIA: Duration = Duration::from_secs(20);

/// Los nodos de un test, tres salvo que se pida otra cantidad. Los puertos salen de `base`: nodos
/// en `base+1..9`, clientes en `base+11..19`, pagos en `base+20` y mail en `base+21`. Al soltarlo
/// se matan los procesos.
pub struct Cluster {
    /// Puerto base del test.
    base: u16,
    /// Cantidad de nodos.
    cantidad: u32,
    /// Un proceso por nodo, en el orden de los ids; `None` si está muerto. Detrás de un candado
    /// para poder matar o relanzar nodos mientras otros hilos del test les hablan.
    procesos: Mutex<Vec<Option<Child>>>,
    /// Directorio temporal con la configuración y los logs.
    directorio: PathBuf,
    /// Duración de las reservas, en milisegundos.
    reserva_ms: u64,
    /// El último nodo que contestó como líder. Un cliente empieza por ahí, en vez de volver a
    /// preguntarle a todos en cada pedido.
    lider_conocido: AtomicU32,
    /// Cuántos ids de pedido se repartieron, para que cada pedido nuevo tenga el suyo.
    pedidos: AtomicU64,
}

impl Cluster {
    /// Puerto del procesador de pagos para un test con este puerto base.
    pub fn puerto_pagos(base: u16) -> u16 {
        base + 20
    }

    /// Puerto del mail para un test con este puerto base.
    pub fn puerto_mail(base: u16) -> u16 {
        base + 21
    }

    /// Arranca tres nodos con el catálogo `eventos` y reservas de `reserva_ms`.
    pub fn levantar(base: u16, eventos: &str, reserva_ms: u64) -> Cluster {
        Cluster::levantar_con(3, base, eventos, reserva_ms)
    }

    /// Arranca `cantidad` nodos, hasta nueve, con el catálogo `eventos` y reservas de
    /// `reserva_ms`.
    pub fn levantar_con(cantidad: u32, base: u16, eventos: &str, reserva_ms: u64) -> Cluster {
        let directorio =
            std::env::temp_dir().join(format!("escenarios-{base}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directorio);
        fs::create_dir_all(&directorio).unwrap();
        let nodos_txt: String = (1..=cantidad as u16)
            .map(|id| {
                format!(
                    "{id} 127.0.0.1:{} 127.0.0.1:{}\n",
                    base + id,
                    base + 10 + id
                )
            })
            .collect();
        fs::write(directorio.join("nodos.txt"), nodos_txt).unwrap();
        fs::write(directorio.join("eventos.txt"), eventos).unwrap();
        let cluster = Cluster {
            base,
            cantidad,
            procesos: Mutex::new((0..cantidad).map(|_| None).collect()),
            directorio,
            reserva_ms,
            lider_conocido: AtomicU32::new(1),
            pedidos: AtomicU64::new(0),
        };
        for id in 1..=cantidad {
            cluster.arrancar(id);
        }
        cluster
    }

    /// Lanza (o relanza) el nodo `id`, que recupera su log de disco si ya tenía uno.
    pub fn arrancar(&self, id: u32) {
        let salida = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.directorio.join(format!("nodo-{id}.out")))
            .unwrap();
        let hijo = Command::new(env!("CARGO_BIN_EXE_nodo"))
            .args(["--id", &id.to_string()])
            .args(["--config", &self.ruta("nodos.txt")])
            .args(["--eventos", &self.ruta("eventos.txt")])
            .args(["--log", &self.ruta(&format!("nodo-{id}.log"))])
            .args(["--latido-ms", &LATIDO_MS.to_string()])
            .args(["--latidos-perdidos", "3"])
            .args(["--reserva-ms", &self.reserva_ms.to_string()])
            .args([
                "--pagos",
                &format!("127.0.0.1:{}", Cluster::puerto_pagos(self.base)),
            ])
            .args([
                "--mail",
                &format!("127.0.0.1:{}", Cluster::puerto_mail(self.base)),
            ])
            .stdout(Stdio::from(salida.try_clone().unwrap()))
            .stderr(Stdio::from(salida))
            .spawn()
            .expect("no se pudo lanzar el nodo");
        self.procesos.lock().unwrap()[id as usize - 1] = Some(hijo);
    }

    /// Ruta de un archivo del directorio del test.
    fn ruta(&self, nombre: &str) -> String {
        self.directorio.join(nombre).to_str().unwrap().to_string()
    }

    /// Mata el proceso del nodo `id`.
    pub fn matar(&self, id: u32) {
        let hijo = self.procesos.lock().unwrap()[id as usize - 1].take();
        if let Some(mut hijo) = hijo {
            let _ = hijo.kill();
            let _ = hijo.wait();
        }
    }

    /// Manda una señal al nodo `id`: `STOP` lo congela sin matarlo y `CONT` lo despierta.
    pub fn senal(&self, id: u32, senal: &str) {
        let pid = self.procesos.lock().unwrap()[id as usize - 1]
            .as_ref()
            .map(Child::id);
        if let Some(pid) = pid {
            let _ = Command::new("kill")
                .args([&format!("-{senal}"), &pid.to_string()])
                .status();
        }
    }

    /// Las entradas confirmadas del log en disco del nodo `id`, como `seq operación`, sin la
    /// época. El archivo se lee a mano, sin el código del nodo: una entrada con una secuencia
    /// que ya estaba reemplaza a esa y a las que seguían, y vale lo anotado hasta el último
    /// registro de commit.
    pub fn log(&self, id: u32) -> Vec<String> {
        let texto = fs::read_to_string(self.ruta(&format!("nodo-{id}.log"))).unwrap_or_default();
        let mut entradas: Vec<String> = Vec::new();
        let mut confirmado = 0;
        for linea in texto.lines() {
            let mut partes = linea.splitn(3, ' ');
            let primero = partes.next().unwrap_or_default();
            let segundo = partes.next().unwrap_or_default();
            if primero == "COMMIT" {
                confirmado = confirmado.max(segundo.parse().unwrap_or(0));
            } else if let Ok(seq) = primero.parse::<usize>() {
                entradas.truncate(seq.saturating_sub(1));
                entradas.push(format!("{seq} {}", partes.next().unwrap_or_default()));
            }
        }
        entradas.truncate(confirmado);
        entradas
    }

    /// Espera a que todos los nodos tengan confirmado el mismo log, hasta lo último que
    /// confirmó el líder, y lo devuelve. Falla si en diez segundos no se igualan, mostrando la
    /// primera diferencia.
    pub fn log_comun(&self) -> Vec<String> {
        let inicio = Instant::now();
        loop {
            let logs: Vec<Vec<String>> = (1..=self.cantidad).map(|id| self.log(id)).collect();
            // las réplicas se enteran de un commit con el mensaje siguiente del líder: dos
            // lecturas iguales seguidas descartan que se hayan leído a mitad de camino
            if logs.windows(2).all(|par| par[0] == par[1]) {
                thread::sleep(Duration::from_millis(2 * LATIDO_MS));
                let otra_vez: Vec<Vec<String>> =
                    (1..=self.cantidad).map(|id| self.log(id)).collect();
                if otra_vez == logs {
                    return logs[0].clone();
                }
                continue;
            }
            if inicio.elapsed() > Duration::from_secs(10) {
                let largo = logs.iter().map(Vec::len).min().unwrap_or(0);
                let distinta = (0..largo).find(|&i| logs.iter().any(|log| log[i] != logs[0][i]));
                panic!(
                    "los logs no se igualaron: largos {:?}, primera diferencia {:?}",
                    logs.iter().map(Vec::len).collect::<Vec<_>>(),
                    distinta.map(|i| logs.iter().map(|log| &log[i]).collect::<Vec<_>>())
                );
            }
            thread::sleep(Duration::from_millis(100));
        }
    }

    /// Manda una línea al nodo `id` y devuelve la respuesta.
    pub fn pedir(&self, id: u32, linea: &str) -> Result<Respuesta, String> {
        let puerto = self.base + 10 + id as u16;
        let direccion = format!("127.0.0.1:{puerto}").parse().unwrap();
        let mut stream = TcpStream::connect_timeout(&direccion, Duration::from_millis(500))
            .map_err(|e| e.to_string())?;
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream
            .write_all(format!("{linea}\n").as_bytes())
            .map_err(|e| e.to_string())?;
        let mut respuesta = String::new();
        BufReader::new(stream)
            .read_line(&mut respuesta)
            .map_err(|e| e.to_string())?;
        Respuesta::parsear(respuesta.trim())
    }

    /// Los nodos que responden `PING`, es decir, los que atienden como líder.
    pub fn lideres(&self) -> Vec<u32> {
        (1..=self.cantidad)
            .filter(|id| matches!(self.pedir(*id, "PING"), Ok(Respuesta::Ok)))
            .collect()
    }

    /// Espera a que haya exactamente un líder y devuelve su id.
    pub fn esperar_lider(&self) -> u32 {
        let inicio = Instant::now();
        while inicio.elapsed() < Duration::from_secs(10) {
            if let [lider] = self.lideres()[..] {
                return lider;
            }
            thread::sleep(Duration::from_millis(100));
        }
        panic!("no hubo un único líder en 10 segundos");
    }

    /// Manda la línea a quien sea líder, siguiendo redirecciones y reintentando ante cortes,
    /// falta de líder o de quórum, como un comprador que no sabe quién es el líder.
    pub fn con_lider(&self, linea: &str) -> Respuesta {
        let inicio = Instant::now();
        let mut candidato = self.lider_conocido.load(Ordering::Relaxed);
        while inicio.elapsed() < PACIENCIA {
            match self.pedir(candidato, linea) {
                Ok(Respuesta::NoLider(Some(direccion))) => {
                    let puerto: u16 = direccion.rsplit(':').next().unwrap().parse().unwrap();
                    candidato = u32::from(puerto - self.base - 10);
                }
                Ok(Respuesta::NoLider(None)) | Ok(Respuesta::SinQuorum) | Err(_) => {
                    candidato = candidato % self.cantidad + 1;
                    thread::sleep(Duration::from_millis(50));
                }
                Ok(respuesta) => {
                    self.lider_conocido.store(candidato, Ordering::Relaxed);
                    return respuesta;
                }
            }
        }
        panic!("el cluster no respondió a {linea}");
    }

    /// Un id de pedido que no se usó antes en este cluster. Quien arma un pedido lo pone en la
    /// línea, y `con_lider` reintenta con esa misma línea: así el reintento lleva el mismo id.
    pub fn id_pedido(&self) -> String {
        format!("ped-{}", self.pedidos.fetch_add(1, Ordering::Relaxed) + 1)
    }

    /// Reserva `cantidad` asientos del evento 1 y devuelve el id, o `None` si no hay lugar.
    pub fn reservar(&self, cantidad: usize) -> Option<u64> {
        match self.con_lider(&format!("RESERVAR {} 1 {cantidad}", self.id_pedido())) {
            Respuesta::Reserva { id, .. } => Some(id),
            Respuesta::Rechazado(_) => None,
            otra => panic!("respuesta inesperada a RESERVAR: {otra}"),
        }
    }

    /// Manda `COMPRAR` con el mismo `operacion_id` hasta que la compra quede decidida o la
    /// rechacen, y devuelve la última respuesta.
    pub fn comprar(&self, reserva: u64, operacion_id: &str) -> Respuesta {
        let inicio = Instant::now();
        let linea = format!("COMPRAR {reserva} {operacion_id} {operacion_id}@mail.com 1000");
        loop {
            let respuesta = self.con_lider(&linea);
            match &respuesta {
                Respuesta::Reserva { estado, .. } if !estado.decidida() => {
                    assert!(
                        inicio.elapsed() < PACIENCIA,
                        "la compra {operacion_id} no se decidió"
                    );
                    thread::sleep(Duration::from_millis(100));
                }
                _ => return respuesta,
            }
        }
    }

    /// Estado de una reserva según el líder.
    pub fn estado_de(&self, reserva: u64) -> EstadoReserva {
        match self.con_lider(&format!("ESTADO {reserva}")) {
            Respuesta::Reserva { estado, .. } => estado,
            otra => panic!("respuesta inesperada a ESTADO {reserva}: {otra}"),
        }
    }

    /// Espera a que ninguna de las reservas esté a mitad de una compra.
    pub fn esperar_terminadas(&self, reservas: &[u64]) {
        let inicio = Instant::now();
        while reservas.iter().any(|r| self.estado_de(*r).esta_pendiente()) {
            assert!(
                inicio.elapsed() < PACIENCIA,
                "quedaron compras sin terminar"
            );
            thread::sleep(Duration::from_millis(200));
        }
    }
}

impl Drop for Cluster {
    fn drop(&mut self) {
        for id in 1..=self.cantidad {
            self.senal(id, "CONT");
            self.matar(id);
        }
        // con CONSERVAR=1 quedan la configuración, los logs y la salida de cada nodo para mirarlos
        if std::env::var("CONSERVAR").is_err() {
            let _ = fs::remove_dir_all(&self.directorio);
        }
    }
}
