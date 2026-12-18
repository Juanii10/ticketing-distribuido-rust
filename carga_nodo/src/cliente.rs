//! Un cliente de carga: una conexión persistente al líder por la que manda el comando M veces,
//! midiendo cada ida y vuelta. Si le toca una réplica sigue la redirección; si la conexión se
//! corta o el nodo deja de ser líder, se reconecta y repite el pedido, con el mismo id.

use crate::config::Config;
use crate::estadisticas::ResultadoCliente;
use nodo::respuesta::Respuesta;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

/// Reintentos antes de dar un pedido por fallado. Mientras se elige un líder nuevo cada vuelta
/// por los nodos gasta varios, así que tienen que alcanzar para lo que dura la elección.
const INTENTOS: usize = 60;

/// Corre los pedidos del cliente `numero` y devuelve sus resultados.
pub fn correr(numero: usize, config: &Config) -> ResultadoCliente {
    let mut resultado = ResultadoCliente::nuevo();
    let mut objetivo = config.nodos[numero % config.nodos.len()].clone();
    let mut conexion: Option<BufReader<TcpStream>> = None;
    for pedido in 0..config.pedidos {
        let linea = config.linea(numero, pedido);
        let mut respondido = false;
        for _ in 0..INTENTOS {
            let stream = match &mut conexion {
                Some(stream) => stream,
                None => match conectar(&objetivo) {
                    Ok(stream) => conexion.insert(stream),
                    Err(_) => {
                        objetivo = siguiente(config, &objetivo);
                        std::thread::sleep(Duration::from_millis(50));
                        continue;
                    }
                },
            };
            let inicio = Instant::now();
            match intercambiar(stream, &linea) {
                Ok(Respuesta::NoLider(Some(direccion))) => {
                    objetivo = direccion;
                    conexion = None;
                }
                Ok(Respuesta::NoLider(None)) | Ok(Respuesta::SinQuorum) => {
                    conexion = None;
                    objetivo = siguiente(config, &objetivo);
                    std::thread::sleep(Duration::from_millis(50));
                }
                Ok(Respuesta::ComandoInvalido) => {
                    resultado.err += 1;
                    respondido = true;
                    break;
                }
                Ok(otra) => {
                    resultado
                        .latencias_us
                        .push(inicio.elapsed().as_micros() as u64);
                    if matches!(otra, Respuesta::Rechazado(_)) {
                        resultado.err += 1;
                    } else {
                        resultado.ok += 1;
                    }
                    respondido = true;
                    break;
                }
                Err(_) => {
                    conexion = None;
                }
            }
        }
        if !respondido {
            resultado.fallas += 1;
        }
    }
    resultado
}

/// Abre una conexión con timeouts.
fn conectar(direccion: &str) -> Result<BufReader<TcpStream>, String> {
    let stream = TcpStream::connect_timeout(
        &direccion.parse().map_err(|e| format!("{e}"))?,
        Duration::from_secs(2),
    )
    .map_err(|e| e.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .map_err(|e| e.to_string())?;
    let _ = stream.set_nodelay(true);
    Ok(BufReader::new(stream))
}

/// Manda una línea y lee la respuesta por la misma conexión.
fn intercambiar(stream: &mut BufReader<TcpStream>, linea: &str) -> Result<Respuesta, String> {
    stream
        .get_mut()
        .write_all(format!("{linea}\n").as_bytes())
        .map_err(|e| e.to_string())?;
    let mut respuesta = String::new();
    let leidos = stream
        .read_line(&mut respuesta)
        .map_err(|e| e.to_string())?;
    if leidos == 0 {
        return Err("conexión cerrada".to_string());
    }
    Respuesta::parsear(respuesta.trim())
}

/// El nodo siguiente en la lista, para probar otro cuando el actual no responde.
fn siguiente(config: &Config, actual: &str) -> String {
    let posicion = config.nodos.iter().position(|n| n == actual).unwrap_or(0);
    config.nodos[(posicion + 1) % config.nodos.len()].clone()
}
