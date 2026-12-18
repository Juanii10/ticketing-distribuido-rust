//! Test de integración del cluster: tres nodos como procesos reales, servicios externos
//! simulados adentro del test, clientes que compran mientras se mata al líder, y las propiedades
//! que la consigna exige: un solo líder, ninguna compra confirmada se pierde, ningún cobro se
//! duplica, y una réplica que vuelve termina con el mismo log que el líder.

use nodo::estado_reserva::EstadoReserva;
use nodo::respuesta::Respuesta;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

/// Puertos de los nodos para hablar entre sí, por id.
const PUERTOS_NODOS: [u16; 3] = [17001, 17002, 17003];
/// Puertos de los nodos para clientes, por id.
const PUERTOS_CLIENTES: [u16; 3] = [18001, 18002, 18003];
/// Puerto del procesador de pagos simulado.
const PUERTO_PAGOS: u16 = 19000;
/// Puerto del mail simulado.
const PUERTO_MAIL: u16 = 19001;
/// Período del latido en los nodos del test, corto para que el failover sea rápido.
const LATIDO_MS: u64 = 100;

/// Procesos del cluster, que se matan al terminar el test aunque falle.
struct Cluster {
    /// Un proceso por nodo, en el orden de los ids; `None` si está muerto.
    nodos: Vec<Option<Child>>,
    /// Directorio temporal con la configuración y los logs.
    directorio: PathBuf,
}

impl Cluster {
    /// Arranca los tres nodos con configuración propia y logs en un directorio temporal.
    fn levantar() -> Cluster {
        let directorio = std::env::temp_dir().join(format!(
            "cluster-test-{}-{}",
            std::process::id(),
            Instant::now().elapsed().as_nanos()
        ));
        fs::create_dir_all(&directorio).unwrap();
        let nodos_txt: String = (1..=3)
            .map(|i| {
                format!(
                    "{i} 127.0.0.1:{} 127.0.0.1:{}\n",
                    PUERTOS_NODOS[i - 1],
                    PUERTOS_CLIENTES[i - 1]
                )
            })
            .collect();
        fs::write(directorio.join("nodos.txt"), nodos_txt).unwrap();
        fs::write(directorio.join("eventos.txt"), "1 Final 50x50\n").unwrap();
        let mut cluster = Cluster {
            nodos: vec![None, None, None],
            directorio,
        };
        for id in 1..=3 {
            cluster.arrancar(id);
        }
        cluster
    }

    /// Lanza (o relanza) el proceso del nodo `id` con su log en el directorio del test.
    fn arrancar(&mut self, id: u32) {
        let salida = fs::File::create(self.directorio.join(format!("nodo-{id}.out"))).unwrap();
        let hijo = Command::new(env!("CARGO_BIN_EXE_nodo"))
            .args(["--id", &id.to_string()])
            .args([
                "--config",
                self.directorio.join("nodos.txt").to_str().unwrap(),
            ])
            .args([
                "--eventos",
                self.directorio.join("eventos.txt").to_str().unwrap(),
            ])
            .args(["--log", self.log_de(id).to_str().unwrap()])
            .args(["--latido-ms", &LATIDO_MS.to_string()])
            .args(["--latidos-perdidos", "3"])
            .args(["--reserva-ms", "1500"])
            .args(["--pagos", &format!("127.0.0.1:{PUERTO_PAGOS}")])
            .args(["--mail", &format!("127.0.0.1:{PUERTO_MAIL}")])
            .stdout(Stdio::from(salida))
            .stderr(Stdio::null())
            .spawn()
            .expect("no se pudo lanzar el nodo");
        self.nodos[id as usize - 1] = Some(hijo);
    }

    /// Ruta del log en disco del nodo `id`.
    fn log_de(&self, id: u32) -> PathBuf {
        self.directorio.join(format!("nodo-{id}.log"))
    }

    /// Mata el proceso del nodo `id`.
    fn matar(&mut self, id: u32) {
        if let Some(mut hijo) = self.nodos[id as usize - 1].take() {
            let _ = hijo.kill();
            let _ = hijo.wait();
        }
    }
}

impl Drop for Cluster {
    fn drop(&mut self) {
        for id in 1..=3 {
            self.matar(id);
        }
        let _ = fs::remove_dir_all(&self.directorio);
    }
}

/// Procesador de pagos simulado: dice `READY` a todo y contesta lo mismo si le repiten un
/// mensaje, como el real. Guarda los montos distintos con los que le llegó el `PREPARE` de cada
/// operación y, cuando llega el `COMMIT`, la cobra por esos montos. Un `COMMIT` repetido no
/// cambia nada, que es lo que pasa cuando un líder nuevo retoma una compra que el anterior dejó a
/// medio hacer. Devuelve lo cobrado: con un solo monto, la operación se cobró como se pidió.
fn mock_pagos() -> Arc<Mutex<HashMap<String, HashSet<String>>>> {
    let cobros = Arc::new(Mutex::new(HashMap::new()));
    let preparadas = Arc::new(Mutex::new(HashMap::<String, HashSet<String>>::new()));
    let listener = TcpListener::bind(("127.0.0.1", PUERTO_PAGOS)).unwrap();
    let registro = Arc::clone(&cobros);
    thread::spawn(move || {
        for conexion in listener.incoming().flatten() {
            let (registro, preparadas) = (Arc::clone(&registro), Arc::clone(&preparadas));
            thread::spawn(move || {
                let mut escritura = conexion.try_clone().unwrap();
                for linea in BufReader::new(conexion).lines().map_while(Result::ok) {
                    let partes: Vec<&str> = linea.split_whitespace().collect();
                    let respuesta = match partes.as_slice() {
                        ["PREPARE", op, monto] => {
                            preparadas
                                .lock()
                                .unwrap()
                                .entry(op.to_string())
                                .or_default()
                                .insert(monto.to_string());
                            "READY"
                        }
                        ["COMMIT", op] => match preparadas.lock().unwrap().get(*op) {
                            Some(montos) => {
                                registro
                                    .lock()
                                    .unwrap()
                                    .insert(op.to_string(), montos.clone());
                                "FINISHED"
                            }
                            None => "ERR NO_PREPARADA",
                        },
                        ["ABORT", _] => "FINISHED",
                        _ => "ERR COMANDO_INVALIDO",
                    };
                    if escritura
                        .write_all(format!("{respuesta}\n").as_bytes())
                        .is_err()
                    {
                        break;
                    }
                }
            });
        }
    });
    cobros
}

/// Mail simulado: dice `READY` a todo y guarda las entradas de cada operación hasta que llega el
/// `COMMIT`. Devuelve las entradas enviadas: una repetida no sale dos veces, como en el real.
fn mock_mail() -> Arc<Mutex<HashSet<String>>> {
    let envios = Arc::new(Mutex::new(HashSet::new()));
    let guardadas = Arc::new(Mutex::new(HashMap::<String, Vec<String>>::new()));
    let listener = TcpListener::bind(("127.0.0.1", PUERTO_MAIL)).unwrap();
    let registro = Arc::clone(&envios);
    thread::spawn(move || {
        for conexion in listener.incoming().flatten() {
            let (registro, guardadas) = (Arc::clone(&registro), Arc::clone(&guardadas));
            thread::spawn(move || {
                let mut escritura = conexion.try_clone().unwrap();
                for linea in BufReader::new(conexion).lines().map_while(Result::ok) {
                    let partes: Vec<&str> = linea.split_whitespace().collect();
                    let respuesta = match partes.as_slice() {
                        ["PREPARE", op, _, entradas @ ..] => {
                            let entradas = entradas.iter().map(|e| e.to_string()).collect();
                            guardadas.lock().unwrap().insert(op.to_string(), entradas);
                            "READY"
                        }
                        ["COMMIT", op] => match guardadas.lock().unwrap().get(*op) {
                            Some(entradas) => {
                                registro.lock().unwrap().extend(entradas.iter().cloned());
                                "FINISHED"
                            }
                            None => "ERR NO_PREPARADA",
                        },
                        ["ABORT", _] => "FINISHED",
                        _ => "ERR COMANDO_INVALIDO",
                    };
                    if escritura
                        .write_all(format!("{respuesta}\n").as_bytes())
                        .is_err()
                    {
                        break;
                    }
                }
            });
        }
    });
    envios
}

/// Manda una línea a un puerto de clientes y devuelve la respuesta parseada.
fn pedir(puerto: u16, linea: &str) -> Result<Respuesta, String> {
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

/// Puertos de clientes que responden `OK` a `PING`, es decir, los nodos que se creen líder.
fn lideres() -> Vec<u16> {
    PUERTOS_CLIENTES
        .iter()
        .copied()
        .filter(|puerto| matches!(pedir(*puerto, "PING"), Ok(Respuesta::Ok)))
        .collect()
}

/// Espera a que haya exactamente un líder y lo devuelve.
fn esperar_lider() -> u16 {
    let inicio = Instant::now();
    while inicio.elapsed() < Duration::from_secs(10) {
        let lideres = lideres();
        if lideres.len() == 1 {
            return lideres[0];
        }
        thread::sleep(Duration::from_millis(100));
    }
    panic!("no hubo un único líder en 10 segundos: {:?}", lideres());
}

/// Un cliente que no sabe quién es líder: prueba puertos, sigue las redirecciones y reintenta
/// ante cortes, siempre con la misma línea. Así es como reintenta un comprador real.
fn con_lider(linea: &str) -> Respuesta {
    let inicio = Instant::now();
    let mut candidatos: Vec<u16> = PUERTOS_CLIENTES.to_vec();
    while inicio.elapsed() < Duration::from_secs(15) {
        let puerto = candidatos[0];
        match pedir(puerto, linea) {
            Ok(Respuesta::NoLider(Some(direccion))) => {
                let redirigido: u16 = direccion.rsplit(':').next().unwrap().parse().unwrap();
                candidatos.retain(|p| *p != redirigido);
                candidatos.insert(0, redirigido);
            }
            Ok(Respuesta::NoLider(None)) | Ok(Respuesta::SinQuorum) | Err(_) => {
                candidatos.rotate_left(1);
                thread::sleep(Duration::from_millis(100));
            }
            Ok(respuesta) => return respuesta,
        }
    }
    panic!("sin respuesta del cluster para {linea}");
}

/// Compra `cantidad` asientos con un `operacion_id` propio y devuelve el id de la reserva una vez
/// que la venta quedó hecha. Si la conexión se corta a mitad de camino, reintenta `RESERVAR` o `COMPRAR` con
/// el mismo id, que es lo que hace que repetirlos no reserve ni cobre dos veces.
fn comprar(operacion_id: &str, cantidad: usize) -> u64 {
    let reservar = format!("RESERVAR r-{operacion_id} 1 {cantidad}");
    let Respuesta::Reserva { id, .. } = con_lider(&reservar) else {
        panic!("no se pudo reservar");
    };
    let inicio = Instant::now();
    while inicio.elapsed() < Duration::from_secs(15) {
        let respuesta = con_lider(&format!(
            "COMPRAR {id} {operacion_id} {operacion_id}@mail.com 1000"
        ));
        match respuesta {
            Respuesta::Reserva { estado, .. } if estado.vendida() => return id,
            Respuesta::Reserva {
                estado: EstadoReserva::Cancelada(motivo),
                ..
            } => panic!("la compra {operacion_id} se canceló: {motivo}"),
            // sin decidir: la compra quedó a medias por el failover; se insiste
            _ => thread::sleep(Duration::from_millis(100)),
        }
    }
    panic!("la compra {operacion_id} no se confirmó");
}

/// Estado de una reserva según el líder.
fn estado_de(reserva: u64) -> EstadoReserva {
    match con_lider(&format!("ESTADO {reserva}")) {
        Respuesta::Reserva { estado, .. } => estado,
        otra => panic!("respuesta inesperada a ESTADO {reserva}: {otra}"),
    }
}

/// Hasta qué secuencia tiene confirmado un nodo, según los registros de commit de su log en
/// disco.
fn confirmado_en(log: &PathBuf) -> u64 {
    fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .filter_map(|linea| linea.strip_prefix("COMMIT "))
        .filter_map(|seq| seq.trim().parse().ok())
        .max()
        .unwrap_or(0)
}

#[test]
fn el_cluster_sobrevive_a_la_caida_del_lider_sin_perder_ni_duplicar_compras() {
    let cobros = mock_pagos();
    let envios = mock_mail();
    let mut cluster = Cluster::levantar();

    // 1. hay exactamente un líder y se puede comprar
    let lider = esperar_lider();
    let mut confirmadas: Vec<(String, u64)> = Vec::new();
    for i in 0..5 {
        let op = format!("op-antes-{i}");
        let reserva = comprar(&op, 2);
        confirmadas.push((op, reserva));
    }

    // 2. muere el líder mientras seis clientes compran a la vez
    let id_lider = PUERTOS_CLIENTES.iter().position(|p| *p == lider).unwrap() as u32 + 1;
    let hilos: Vec<_> = (0..6)
        .map(|c| {
            thread::spawn(move || {
                (0..4)
                    .map(|i| {
                        let op = format!("op-durante-{c}-{i}");
                        let reserva = comprar(&op, 1);
                        (op, reserva)
                    })
                    .collect::<Vec<_>>()
            })
        })
        .collect();
    thread::sleep(Duration::from_millis(150));
    cluster.matar(id_lider);
    for hilo in hilos {
        confirmadas.extend(hilo.join().unwrap());
    }

    // 3. hay un único líder nuevo, distinto del caído
    let nuevo = esperar_lider();
    assert_ne!(nuevo, lider, "el líder caído no puede seguir siendo líder");

    // 4. ninguna compra confirmada se perdió, y las que el líder caído dejó a medias las
    //    termina el nuevo
    for (op, reserva) in &confirmadas {
        assert!(
            estado_de(*reserva).vendida(),
            "la compra {op} (reserva {reserva}) se perdió en el failover"
        );
    }
    let inicio = Instant::now();
    while confirmadas
        .iter()
        .any(|(_, reserva)| estado_de(*reserva) != EstadoReserva::Terminada)
    {
        assert!(
            inicio.elapsed() < Duration::from_secs(15),
            "quedaron compras confirmadas sin terminar"
        );
        thread::sleep(Duration::from_millis(200));
    }

    // 5. cada compra confirmada se cobró, con su `operacion_id` y su monto, y no se cobró
    //    ninguna otra
    let cobros = cobros.lock().unwrap();
    assert_eq!(
        cobros.len(),
        confirmadas.len(),
        "cobros distintos de compras confirmadas"
    );
    let un_cobro = HashSet::from(["1000".to_string()]);
    for (op, _) in &confirmadas {
        assert_eq!(
            cobros.get(op),
            Some(&un_cobro),
            "la operación {op} no se cobró como se pidió"
        );
    }
    // y salió una entrada por asiento, sin repetir: 5 compras de 2 y 24 de 1
    assert_eq!(envios.lock().unwrap().len(), 5 * 2 + 24);

    // 6. el nodo caído vuelve, se pone al día y termina con lo mismo confirmado que el líder
    cluster.arrancar(id_lider);
    let id_nuevo = PUERTOS_CLIENTES.iter().position(|p| *p == nuevo).unwrap() as u32 + 1;
    let inicio = Instant::now();
    loop {
        let (a, b) = (
            confirmado_en(&cluster.log_de(id_lider)),
            confirmado_en(&cluster.log_de(id_nuevo)),
        );
        if a == b && a > 0 {
            break;
        }
        assert!(
            inicio.elapsed() < Duration::from_secs(10),
            "el nodo {id_lider} no se puso al día: tiene confirmado hasta la {a} y el líder hasta la {b}"
        );
        thread::sleep(Duration::from_millis(200));
    }
    let inicio = Instant::now();
    while lideres().len() != 1 {
        assert!(
            inicio.elapsed() < Duration::from_secs(10),
            "no hubo un único líder 10 segundos después de volver el nodo caído: {:?}",
            lideres()
        );
        thread::sleep(Duration::from_millis(100));
    }
    // y se mantiene: no es un estado de paso
    for _ in 0..5 {
        thread::sleep(Duration::from_millis(200));
        assert_eq!(lideres().len(), 1, "el único líder dejó de serlo");
    }
}
