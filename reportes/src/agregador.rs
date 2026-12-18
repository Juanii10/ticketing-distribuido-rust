//! Va sumando las operaciones del log, en orden, hasta tener el reporte.

use crate::en_curso::EnCurso;
use crate::reporte::Reporte;
use nodo::operacion::Operacion;
use std::collections::HashMap;

/// Suma solo las ventas confirmadas: una reserva liberada, una compra abortada o una
/// que todavía no se confirmó no cuentan. Es la única lógica de los reportes; las dos alternativas
/// solo cambian de dónde le llegan las operaciones.
#[derive(Default)]
pub struct Agregador {
    /// Reservas que ya empezaron y todavía no terminaron.
    en_curso: HashMap<u64, EnCurso>,
    /// Lo acumulado hasta ahora.
    reporte: Reporte,
}

impl Agregador {
    /// Agregador vacío.
    pub fn nuevo() -> Self {
        Self::default()
    }

    /// Suma una operación. Las operaciones tienen que llegar en el orden del log.
    pub fn sumar(&mut self, operacion: &Operacion) {
        match operacion {
            Operacion::Reservar {
                evento,
                reserva,
                asientos,
                ..
            } => {
                self.en_curso.insert(
                    *reserva,
                    EnCurso {
                        evento: *evento,
                        entradas: asientos.len() as u64,
                        monto: 0,
                    },
                );
            }
            Operacion::Preparar { reserva, monto, .. } => {
                if let Some(en_curso) = self.en_curso.get_mut(reserva) {
                    en_curso.monto = *monto;
                }
            }
            // validar una entrada no cambia lo vendido ni lo recaudado, y que la compra termine
            // tampoco: la venta ya se contó con su commit
            Operacion::Terminar { .. } | Operacion::Validar { .. } | Operacion::Vacia => {}
            Operacion::Confirmar { reserva, .. } => {
                if let Some(en_curso) = self.en_curso.remove(reserva) {
                    let total = self.reporte.por_evento.entry(en_curso.evento).or_default();
                    total.entradas += en_curso.entradas;
                    total.ingresos += en_curso.monto;
                }
            }
            Operacion::Liberar { reserva, .. } | Operacion::Abortar { reserva } => {
                self.en_curso.remove(reserva);
            }
        }
    }

    /// El reporte con todo lo sumado.
    pub fn terminar(self) -> Reporte {
        self.reporte
    }
}
