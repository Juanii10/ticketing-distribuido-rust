//! Servicio de mail simulado dentro del test, con fallas deterministas.

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

/// Mail simulado: guarda las entradas de cada operación con el `PREPARE` y las manda con el
/// `COMMIT`, sin repetir, como el mock real.
pub struct MockMail {
    /// Entradas guardadas de cada operación, hasta que se mandan o se descartan.
    guardadas: Arc<Mutex<HashMap<String, Vec<String>>>>,
    /// Entradas enviadas.
    enviadas: Arc<Mutex<HashSet<String>>>,
    /// Si responde; apagado contesta `ERR NO_DISPONIBLE` a todo.
    disponible: Arc<AtomicBool>,
}

impl MockMail {
    /// Escucha en `puerto` y contesta `ERR NO_DISPONIBLE` a uno de cada `falla_cada` mensajes
    /// (cero: nunca).
    pub fn levantar(puerto: u16, falla_cada: u32) -> MockMail {
        let mail = MockMail {
            guardadas: Arc::new(Mutex::new(HashMap::new())),
            enviadas: Arc::new(Mutex::new(HashSet::new())),
            disponible: Arc::new(AtomicBool::new(true)),
        };
        let mensajes = Arc::new(AtomicU32::new(0));
        let listener = TcpListener::bind(("127.0.0.1", puerto)).unwrap();
        let (guardadas, enviadas, disponible) = (
            Arc::clone(&mail.guardadas),
            Arc::clone(&mail.enviadas),
            Arc::clone(&mail.disponible),
        );
        thread::spawn(move || {
            for conexion in listener.incoming().flatten() {
                let (guardadas, enviadas, disponible, mensajes) = (
                    Arc::clone(&guardadas),
                    Arc::clone(&enviadas),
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
                        let respuesta = match partes.as_slice() {
                            ["PREPARE" | "COMMIT" | "ABORT", ..] if falla => "ERR NO_DISPONIBLE",
                            ["PREPARE", op, _, entradas @ ..] => {
                                let entradas = entradas.iter().map(|e| e.to_string()).collect();
                                guardadas
                                    .lock()
                                    .unwrap()
                                    .entry(op.to_string())
                                    .or_insert(entradas);
                                "READY"
                            }
                            ["COMMIT", op] => match guardadas.lock().unwrap().get(*op) {
                                Some(entradas) => {
                                    enviadas.lock().unwrap().extend(entradas.iter().cloned());
                                    "FINISHED"
                                }
                                None => "ERR NO_PREPARADA",
                            },
                            ["ABORT", op] => {
                                guardadas.lock().unwrap().remove(*op);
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
        mail
    }

    /// Enciende o apaga el servicio.
    pub fn poner_disponible(&self, disponible: bool) {
        self.disponible.store(disponible, Ordering::SeqCst);
    }

    /// Entradas que se mandaron.
    pub fn enviadas(&self) -> HashSet<String> {
        self.enviadas.lock().unwrap().clone()
    }
}
