//! Proceso de reportes batch: lee el log de un nodo e imprime un reporte. Corre aparte del
//! nodo, así que no le quita tiempo a las compras (ver el benchmark de `reportes`).
//!
//! Uso:
//! - `reporte_log <log>`: ventas confirmadas por evento, de todo el log.
//! - `reporte_log diario <log> [AAAA-MM-DD]`: ventas concretadas de un día. Sin fecha, reporta
//!   el día anterior, para correrlo pasada la medianoche.
//! - `reporte_log mensual <log> [AAAA-MM]`: operaciones con el procesador de pagos de un mes,
//!   totalizadas por estado final. Sin mes, reporta el mes anterior.
//!
//! Las fechas son UTC. Para que corran solos, se programan con `cron`, por ejemplo:
//! `5 0 * * * reporte_log diario datos/nodo-1.log >> reportes/diario.txt` y
//! `10 0 1 * * reporte_log mensual datos/nodo-1.log >> reportes/mensual.txt`.

use reportes::fecha::Fecha;
use reportes::mes::Mes;
use reportes::reporte_desde_archivo;
use reportes::reporte_diario::ReporteDiario;
use reportes::reporte_pagos::ReportePagos;
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

/// Cómo se usa, para los errores de argumentos.
const USO: &str = "uso: reporte_log <log> | reporte_log diario <log> [AAAA-MM-DD] | reporte_log mensual <log> [AAAA-MM]";

/// Instante actual en milisegundos UNIX.
fn ahora_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

/// Arma el texto del reporte que piden los argumentos.
fn reporte(args: &[String]) -> Result<String, String> {
    match args {
        [ruta] => Ok(reporte_desde_archivo::generar(ruta)?.texto()),
        [tipo, ruta, resto @ ..] if tipo == "diario" && resto.len() <= 1 => {
            let fecha = match resto.first() {
                Some(texto) => Fecha::parsear(texto)?,
                None => Fecha::ayer(ahora_ms()),
            };
            let operaciones = reporte_desde_archivo::leer_operaciones(ruta)?;
            Ok(ReporteDiario::generar(&operaciones, fecha).texto())
        }
        [tipo, ruta, resto @ ..] if tipo == "mensual" && resto.len() <= 1 => {
            let mes = match resto.first() {
                Some(texto) => Mes::parsear(texto)?,
                None => Mes::anterior_a(Fecha::desde_ms(ahora_ms())),
            };
            let operaciones = reporte_desde_archivo::leer_operaciones(ruta)?;
            Ok(ReportePagos::generar(&operaciones, mes).texto())
        }
        _ => Err(USO.to_string()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match reporte(&args) {
        Ok(texto) => {
            print!("{texto}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
