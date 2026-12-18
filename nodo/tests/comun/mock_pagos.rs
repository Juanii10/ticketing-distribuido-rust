//! Procesador de pagos simulado dentro del test, con fallas deterministas: así un escenario que
//! falla vuelve a fallar igual.

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

/// Procesador de pagos simulado. Recuerda qué contestó al `PREPARE` de cada operación, como el
/// mock real, y qué operaciones llegó a cobrar.
pub struct MockPagos {
    /// Lo que se contestó al `PREPARE` de cada operación: `true` si fue `READY`.
    preparadas: Arc<Mutex<HashMap<String, bool>>>,
    /// Operaciones cobradas: las que recibieron el `COMMIT`.
    cobradas: Arc<Mutex<HashSet<String>>>,
    /// Si responde; apagado contesta `ERR NO_DISPONIBLE` a todo.
    disponible: Arc<AtomicBool>,
}

impl MockPagos {
    /// Escucha en `puerto`. Contesta `ERR NO_DISPONIBLE` a uno de cada `falla_cada` mensajes y
    /// rechaza una de cada `rechaza_cada` operaciones nuevas (cero: nunca). Antes de contestar
    /// cada mensaje espera `latencia`, para dar tiempo a que otro pedido, o una caída, se cruce
    /// con la compra.
    pub fn levantar(
        puerto: u16,
        falla_cada: u32,
        rechaza_cada: u32,
        latencia: Duration,
    ) -> MockPagos {
        let pagos = MockPagos {
            preparadas: Arc::new(Mutex::new(HashMap::new())),
            cobradas: Arc::new(Mutex::new(HashSet::new())),
            disponible: Arc::new(AtomicBool::new(true)),
        };
        let mensajes = Arc::new(AtomicU32::new(0));
        let listener = TcpListener::bind(("127.0.0.1", puerto)).unwrap();
        let (preparadas, cobradas, disponible) = (
            Arc::clone(&pagos.preparadas),
            Arc::clone(&pagos.cobradas),
            Arc::clone(&pagos.disponible),
        );
        thread::spawn(move || {
            for conexion in listener.incoming().flatten() {
                let (preparadas, cobradas, disponible, mensajes) = (
                    Arc::clone(&preparadas),
                    Arc::clone(&cobradas),
                    Arc::clone(&disponible),
                    Arc::clone(&mensajes),
                );
                thread::spawn(move || {
                    let mut escritura = conexion.try_clone().unwrap();
                    for linea in BufReader::new(conexion).lines().map_while(Result::ok) {
                        let partes: Vec<&str> = linea.split_whitespace().collect();
                        let n = mensajes.fetch_add(1, Ordering::SeqCst) + 1;
                        let falla = !disponible.load(Ordering::SeqCst)
                            || (falla_cada > 0 && n.is_multiple_of(falla_cada));
                        thread::sleep(latencia);
                        let respuesta = match partes.as_slice() {
                            ["PREPARE" | "COMMIT" | "ABORT", ..] if falla => "ERR NO_DISPONIBLE",
                            ["PREPARE", op, _] => {
                                let mut preparadas = preparadas.lock().unwrap();
                                let nuevas = preparadas.len() as u32 + 1;
                                let puede = *preparadas.entry(op.to_string()).or_insert(
                                    rechaza_cada == 0 || !nuevas.is_multiple_of(rechaza_cada),
                                );
                                if puede { "READY" } else { "RECHAZADO" }
                            }
                            ["COMMIT", op] => {
                                if preparadas.lock().unwrap().get(*op) == Some(&true) {
                                    cobradas.lock().unwrap().insert(op.to_string());
                                    "FINISHED"
                                } else {
                                    "ERR NO_PREPARADA"
                                }
                            }
                            ["ABORT", op] => {
                                // si el PREPARE todavía no había llegado, cuando llegue se rechaza
                                preparadas
                                    .lock()
                                    .unwrap()
                                    .entry(op.to_string())
                                    .or_insert(false);
                                "FINISHED"
                            }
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
        pagos
    }

    /// Enciende o apaga el procesador.
    pub fn poner_disponible(&self, disponible: bool) {
        self.disponible.store(disponible, Ordering::SeqCst);
    }

    /// Las operaciones que se cobraron.
    pub fn cobradas(&self) -> HashSet<String> {
        self.cobradas.lock().unwrap().clone()
    }

    /// Las operaciones a las que se les contestó `RECHAZADO`.
    pub fn rechazadas(&self) -> HashSet<String> {
        self.preparadas
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, puede)| !**puede)
            .map(|(op, _)| op.clone())
            .collect()
    }
}
