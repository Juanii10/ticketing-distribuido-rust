//! Alternativa 2: un proceso aparte lee el log en disco, sin tocar al nodo.

use crate::agregador::Agregador;
use crate::reporte::Reporte;
use nodo::log_disco;
use nodo::operacion::Operacion;

/// Genera el reporte leyendo el archivo de log en `ruta`. Cuenta solo las entradas confirmadas:
/// lo que el nodo anotó después de su último registro de commit todavía puede descartarse. Un
/// log que no se entiende es un error: no se reporta a medias.
pub fn generar(ruta: &str) -> Result<Reporte, String> {
    let mut agregador = Agregador::nuevo();
    for operacion in leer_operaciones(ruta)? {
        agregador.sumar(&operacion);
    }
    Ok(agregador.terminar())
}

/// Las operaciones confirmadas del log en `ruta`, en orden. Es lo que leen los reportes diario y
/// mensual, que necesitan recorrer el log completo para seguir cada compra hasta su final.
pub fn leer_operaciones(ruta: &str) -> Result<Vec<Operacion>, String> {
    Ok(log_disco::leer_confirmadas(ruta)?
        .into_iter()
        .map(|entrada| entrada.operacion)
        .collect())
}
