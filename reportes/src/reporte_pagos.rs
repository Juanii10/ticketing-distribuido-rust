//! Reporte mensual impositivo: las operaciones con el procesador de pagos de un mes,
//! totalizadas por su estado final.

use crate::estado_pago::EstadoPago;
use crate::mes::Mes;
use crate::pago_en_log::PagoEnLog;
use crate::total_pagos::TotalPagos;
use nodo::operacion::Operacion;
use std::collections::{BTreeMap, HashMap};

/// Cantidad y monto de los cobros de un mes, por estado final.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ReportePagos {
    /// Mes reportado.
    pub mes: Mes,
    /// Totales por estado; solo aparecen los estados que tuvieron alguna operación.
    pub por_estado: BTreeMap<EstadoPago, TotalPagos>,
}

impl ReportePagos {
    /// Recorre el log completo siguiendo cada cobro hasta su último estado, y totaliza los que
    /// se iniciaron en el mes. Un cobro entra en el mes en que se registró (`PREPARAR`), aunque
    /// su resultado llegue después: así cada operación con el procesador se cuenta una sola vez.
    pub fn generar<'a>(operaciones: impl IntoIterator<Item = &'a Operacion>, mes: Mes) -> Self {
        let mut pagos: HashMap<u64, PagoEnLog> = HashMap::new();
        for operacion in operaciones {
            let (reserva, estado) = match operacion {
                Operacion::Preparar {
                    reserva,
                    monto,
                    en_ms,
                    ..
                } => {
                    pagos.insert(
                        *reserva,
                        PagoEnLog {
                            en_ms: *en_ms,
                            monto: *monto,
                            estado: EstadoPago::Pendiente,
                        },
                    );
                    continue;
                }
                Operacion::Confirmar { reserva, .. } => (reserva, EstadoPago::AprobadoSinTerminar),
                Operacion::Abortar { reserva } => (reserva, EstadoPago::Rechazado),
                Operacion::Terminar { reserva } => {
                    // el fin de una compra abortada no cambia nada: sigue rechazada
                    if let Some(pago) = pagos.get_mut(reserva)
                        && pago.estado == EstadoPago::AprobadoSinTerminar
                    {
                        pago.estado = EstadoPago::Aprobado;
                    }
                    continue;
                }
                // una reserva liberada sin que la empezaran a comprar no es un pago
                Operacion::Liberar { .. }
                | Operacion::Reservar { .. }
                | Operacion::Validar { .. }
                | Operacion::Vacia => {
                    continue;
                }
            };
            if let Some(pago) = pagos.get_mut(reserva) {
                pago.estado = estado;
            }
        }
        let mut por_estado: BTreeMap<EstadoPago, TotalPagos> = BTreeMap::new();
        for pago in pagos.values().filter(|p| mes.contiene(p.en_ms)) {
            let total = por_estado.entry(pago.estado).or_default();
            total.cantidad += 1;
            total.monto += pago.monto;
        }
        ReportePagos { mes, por_estado }
    }

    /// El reporte en texto: una línea por estado y el total del mes.
    pub fn texto(&self) -> String {
        let mut texto = format!("pagos del mes {} por estado final\n", self.mes);
        for (estado, total) in &self.por_estado {
            texto.push_str(&format!(
                "estado={estado} operaciones={} monto={}\n",
                total.cantidad, total.monto
            ));
        }
        let cantidad: u64 = self.por_estado.values().map(|t| t.cantidad).sum();
        let monto: u64 = self.por_estado.values().map(|t| t.monto).sum();
        texto.push_str(&format!("total mes operaciones={cantidad} monto={monto}\n"));
        texto
    }
}
