//! Lo que pasó con cada reserva según el log en disco, reconstruido sin el estado replicado del
//! nodo, y las propiedades de consistencia de la consigna verificadas sobre eso.

use inventario::asiento_id::AsientoId;
use nodo::estado_reserva::EstadoReserva;
use nodo::motivo_liberacion::MotivoLiberacion;
use nodo::operacion::Operacion;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// Para cada reserva: sus asientos, su último estado y el `operacion_id` con el que se compró.
pub struct Historial {
    /// Reservas por id.
    reservas: BTreeMap<u64, (Vec<AsientoId>, EstadoReserva, Option<String>)>,
    /// Compras ya decididas, con commit o con abort, a las que les falta anotar que terminaron.
    sin_terminar: BTreeSet<u64>,
}

impl Historial {
    /// Recorre un log de líneas `seq operación`, las entradas confirmadas, y sigue cada reserva
    /// hasta su último estado.
    pub fn desde_log(log: &[String]) -> Historial {
        let mut reservas = BTreeMap::new();
        let mut sin_terminar = BTreeSet::new();
        for linea in log {
            let (_, texto) = linea.split_once(' ').unwrap();
            let operacion = Operacion::parsear(texto).unwrap();
            let Some(id) = operacion.reserva() else {
                continue;
            };
            // con if let y no con match: así no depende de qué otras operaciones tenga el log
            if let Operacion::Reservar { asientos, .. } = operacion {
                reservas.insert(id, (asientos, EstadoReserva::Reservada, None));
            } else if let Operacion::Preparar { operacion_id, .. } = operacion {
                let reserva = reservas.get_mut(&id).unwrap();
                reserva.1 = EstadoReserva::Preparando;
                reserva.2 = Some(operacion_id);
            } else if let Operacion::Confirmar { .. } = operacion {
                reservas.get_mut(&id).unwrap().1 = EstadoReserva::Confirmada;
                sin_terminar.insert(id);
            } else if let Operacion::Abortar { .. } = operacion {
                reservas.get_mut(&id).unwrap().1 =
                    EstadoReserva::Cancelada(MotivoLiberacion::Rechazado);
                sin_terminar.insert(id);
            } else if let Operacion::Terminar { .. } = operacion {
                let reserva = reservas.get_mut(&id).unwrap();
                if reserva.1 == EstadoReserva::Confirmada {
                    reserva.1 = EstadoReserva::Terminada;
                }
                sin_terminar.remove(&id);
            } else if let Operacion::Liberar { motivo, .. } = operacion {
                reservas.get_mut(&id).unwrap().1 = EstadoReserva::Cancelada(motivo);
            }
        }
        Historial {
            reservas,
            sin_terminar,
        }
    }

    /// Ids de todas las reservas del log.
    pub fn reservas(&self) -> Vec<u64> {
        self.reservas.keys().copied().collect()
    }

    /// Último estado de una reserva.
    pub fn estado(&self, reserva: u64) -> Option<EstadoReserva> {
        self.reservas.get(&reserva).map(|r| r.1)
    }

    /// Las compras que quedaron a medias: sin decidir, o decididas sin que se anotara que
    /// terminaron.
    pub fn a_medias(&self) -> Vec<u64> {
        self.reservas
            .iter()
            .filter(|(id, (_, estado, _))| {
                *estado == EstadoReserva::Preparando || self.sin_terminar.contains(id)
            })
            .map(|(id, _)| *id)
            .collect()
    }

    /// Cuántas reservas terminaron en cada estado, para los mensajes de los tests.
    pub fn resumen(&self) -> BTreeMap<String, usize> {
        let mut resumen = BTreeMap::new();
        for (_, estado, _) in self.reservas.values() {
            *resumen.entry(estado.to_string()).or_insert(0) += 1;
        }
        resumen
    }

    /// Las violaciones de consistencia que se encuentran, cruzando el log con lo que registraron
    /// los servicios externos: un asiento con dos dueños, un cobro sin la venta anotada, un
    /// rechazo que no liberó la reserva, una compra terminada sin su cobro o sin sus entradas,
    /// una entrada que salió sin venta o sin cobro.
    pub fn problemas(
        &self,
        cobradas: &HashSet<String>,
        rechazadas: &HashSet<String>,
        mails: &HashSet<String>,
    ) -> Vec<String> {
        let mut problemas = Vec::new();
        let mut duenos: HashMap<AsientoId, u64> = HashMap::new();
        for (id, (asientos, estado, _)) in &self.reservas {
            if matches!(estado, EstadoReserva::Cancelada(_)) {
                continue;
            }
            for asiento in asientos {
                if let Some(otro) = duenos.insert(*asiento, *id) {
                    problemas.push(format!(
                        "el asiento {asiento} es de las reservas {otro} y {id}"
                    ));
                }
            }
        }
        let por_operacion: HashMap<&str, u64> = self
            .reservas
            .iter()
            .filter_map(|(id, (_, _, op))| op.as_deref().map(|op| (op, *id)))
            .collect();
        for op in cobradas {
            match por_operacion.get(op.as_str()) {
                None => problemas.push(format!("cobro de {op} sin PREPARAR en el log")),
                Some(id) if !self.reservas[id].1.vendida() => problemas.push(format!(
                    "pagos cobró {op}, pero la reserva {id} quedó {}",
                    self.reservas[id].1
                )),
                Some(_) => {}
            }
        }
        for op in rechazadas {
            let Some(id) = por_operacion.get(op.as_str()) else {
                problemas.push(format!("rechazo de {op} sin PREPARAR en el log"));
                continue;
            };
            let estado = self.reservas[id].1;
            if estado != EstadoReserva::Cancelada(MotivoLiberacion::Rechazado) {
                problemas.push(format!(
                    "pagos rechazó {op}, pero la reserva {id} quedó {estado}"
                ));
            }
        }
        for (id, (asientos, estado, op)) in &self.reservas {
            if *estado != EstadoReserva::Terminada {
                continue;
            }
            if !op.as_ref().is_some_and(|op| cobradas.contains(op)) {
                problemas.push(format!("la reserva {id} terminó sin que pagos la cobrara"));
            }
            for asiento in asientos {
                if !mails.contains(&format!("{id}-{asiento}")) {
                    problemas.push(format!(
                        "la reserva {id} terminó sin que saliera la entrada {asiento}"
                    ));
                }
            }
        }
        for entrada in mails {
            let id: u64 = entrada.split('-').next().unwrap().parse().unwrap();
            let Some((_, estado, op)) = self.reservas.get(&id) else {
                problemas.push(format!(
                    "salió la entrada {entrada} de una reserva que no está"
                ));
                continue;
            };
            if !estado.vendida() {
                problemas.push(format!(
                    "salió la entrada {entrada} de una reserva {estado}"
                ));
            }
            if !op.as_ref().is_some_and(|op| cobradas.contains(op)) {
                problemas.push(format!("salió la entrada {entrada} sin que pagos cobrara"));
            }
        }
        problemas
    }
}
