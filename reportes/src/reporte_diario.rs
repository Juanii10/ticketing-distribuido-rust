//! Reporte diario impositivo: todas las ventas concretadas en un día.

use crate::fecha::Fecha;
use crate::reserva_en_log::ReservaEnLog;
use crate::venta_concretada::VentaConcretada;
use nodo::operacion::Operacion;
use std::collections::{BTreeMap, HashMap};

/// Las ventas confirmadas en un día (UTC), en el orden del log.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ReporteDiario {
    /// Día reportado.
    pub fecha: Fecha,
    /// Ventas confirmadas ese día.
    pub ventas: Vec<VentaConcretada>,
}

impl ReporteDiario {
    /// Recorre las operaciones del log en orden y se queda con las confirmaciones del día.
    /// Una venta es concretada cuando su `CONFIRMAR` quedó en el log: es el commit de la
    /// compra, y desde ahí el cobro y el envío de las entradas ya no se pueden negar.
    pub fn generar<'a>(operaciones: impl IntoIterator<Item = &'a Operacion>, fecha: Fecha) -> Self {
        let mut reservas: HashMap<u64, ReservaEnLog> = HashMap::new();
        let mut ventas = Vec::new();
        for operacion in operaciones {
            match operacion {
                Operacion::Reservar {
                    evento,
                    reserva,
                    asientos,
                    ..
                } => {
                    reservas.insert(
                        *reserva,
                        ReservaEnLog {
                            evento: *evento,
                            entradas: asientos.len() as u64,
                            monto: 0,
                        },
                    );
                }
                Operacion::Preparar { reserva, monto, .. } => {
                    if let Some(r) = reservas.get_mut(reserva) {
                        r.monto = *monto;
                    }
                }
                Operacion::Confirmar { reserva, en_ms } => {
                    if let Some(r) = reservas.remove(reserva)
                        && Fecha::desde_ms(*en_ms) == fecha
                    {
                        ventas.push(VentaConcretada {
                            reserva: *reserva,
                            evento: r.evento,
                            entradas: r.entradas,
                            monto: r.monto,
                            en_ms: *en_ms,
                        });
                    }
                }
                Operacion::Liberar { reserva, .. } | Operacion::Abortar { reserva } => {
                    reservas.remove(reserva);
                }
                Operacion::Terminar { .. } | Operacion::Validar { .. } | Operacion::Vacia => {}
            }
        }
        ReporteDiario { fecha, ventas }
    }

    /// El reporte en texto: una línea por venta, una de total por evento y el total del día.
    pub fn texto(&self) -> String {
        let mut texto = format!("ventas concretadas del {}\n", self.fecha);
        let mut por_evento: BTreeMap<u32, (u64, u64)> = BTreeMap::new();
        for v in &self.ventas {
            texto.push_str(&format!(
                "venta reserva={} evento={} entradas={} monto={} en_ms={}\n",
                v.reserva, v.evento, v.entradas, v.monto, v.en_ms
            ));
            let total = por_evento.entry(v.evento).or_default();
            total.0 += v.entradas;
            total.1 += v.monto;
        }
        for (evento, (entradas, monto)) in &por_evento {
            texto.push_str(&format!(
                "total evento={evento} entradas={entradas} monto={monto}\n"
            ));
        }
        let entradas: u64 = por_evento.values().map(|t| t.0).sum();
        let monto: u64 = por_evento.values().map(|t| t.1).sum();
        texto.push_str(&format!(
            "total dia ventas={} entradas={entradas} monto={monto}\n",
            self.ventas.len()
        ));
        texto
    }
}
