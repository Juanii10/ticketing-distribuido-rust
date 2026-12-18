//! Alternativa 1: un hilo del propio nodo recorre el log que está en memoria.

use crate::agregador::Agregador;
use crate::reporte::Reporte;
use nodo::log_nodo::LogNodo;
use nodo::operacion::Operacion;
use std::sync::Mutex;

/// Genera el reporte leyendo el log del nodo de a `lote` entradas, hasta la última confirmada.
/// El candado del log se toma solo para copiar cada lote y se suelta antes de sumarlo, así un
/// lote chico deja pasar a las compras entre uno y otro; con `usize::MAX` se copia todo de una
/// vez.
pub fn generar(log: &Mutex<LogNodo>, lote: usize) -> Reporte {
    let mut agregador = Agregador::nuevo();
    let mut desde = 1;
    loop {
        let entradas: Vec<Operacion> = {
            let log = log.lock().unwrap();
            let confirmado = log.confirmado();
            log.desde(desde, lote)
                .iter()
                .take_while(|entrada| entrada.seq <= confirmado)
                .map(|entrada| entrada.operacion.clone())
                .collect()
        };
        if entradas.is_empty() {
            break;
        }
        desde += entradas.len() as u64;
        for operacion in &entradas {
            agregador.sumar(operacion);
        }
    }
    agregador.terminar()
}
