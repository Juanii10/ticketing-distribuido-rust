//! Lógica de un hilo de carga contra el servidor de validación.

use crate::config::Config;
use crate::estadisticas::ResultadoHilo;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::time::Instant;

/// Ejecuta las rondas de validaciones de un hilo y devuelve sus resultados.
/// El hilo `indice` arranca en una entrada distinta para que los hilos choquen entre sí.
pub fn ejecutar_hilo(config: &Config, indice: usize) -> Result<ResultadoHilo, String> {
    let mut stream = TcpStream::connect(&config.direccion).map_err(|e| format!("conexión: {e}"))?;
    stream
        .set_nodelay(true)
        .map_err(|e| format!("nodelay: {e}"))?;
    let clon = stream.try_clone().map_err(|e| format!("clonar: {e}"))?;
    let mut lector = BufReader::new(clon);
    let mut resultado = ResultadoHilo::nuevo();
    for _ in 0..config.rondas {
        for i in 0..config.entradas {
            let id = (i + indice) % config.entradas;
            let inicio = Instant::now();
            writeln!(stream, "VALIDAR e{id}").map_err(|e| format!("envío: {e}"))?;
            let mut linea = String::new();
            let leidos = lector
                .read_line(&mut linea)
                .map_err(|e| format!("lectura: {e}"))?;
            if leidos == 0 {
                return Err("el servidor cerró la conexión".to_string());
            }
            resultado
                .latencias_us
                .push(inicio.elapsed().as_micros() as u64);
            match linea.trim() {
                "OK" => resultado.aceptadas += 1,
                "ERR ENTRADA_YA_USADA" => resultado.ya_usadas += 1,
                "ERR ENTRADA_INEXISTENTE" => resultado.inexistentes += 1,
                _ => resultado.otras += 1,
            }
        }
    }
    Ok(resultado)
}
