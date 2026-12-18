//! Pedidos de escritura y la decisión que el líder toma sobre cada uno. Los cuatro primeros
//! vienen de los clientes; los demás los genera el propio nodo al avanzar una compra o vencer
//! reservas. Decidir es una función del estado replicado y de lo que el líder le pasa, sin red
//! ni reloj propio, para poder testearla.

use crate::comando::Comando;
use crate::decision::Decision;
use crate::entrada_id::EntradaId;
use crate::estado_replicado::EstadoReplicado;
use crate::estado_reserva::EstadoReserva;
use crate::motivo_liberacion::MotivoLiberacion;
use crate::operacion::Operacion;
use crate::respuesta::Respuesta;
use crate::traza;
use inventario::asiento_id::AsientoId;

/// Comando de cliente que cambia el estado. Solo lo procesa el hilo escritor del líder.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Pedido {
    /// Reservar asientos de un evento.
    Reservar {
        /// Id del pedido elegido por el cliente.
        id_pedido: String,
        /// Evento del que se reserva.
        evento: u32,
        /// Cuántos asientos.
        cantidad: usize,
    },
    /// Comprar una reserva.
    Comprar {
        /// Reserva a comprar.
        reserva: u64,
        /// Id de la compra elegido por el cliente.
        operacion_id: String,
        /// Dirección a la que se manda la entrada.
        email: String,
        /// Monto en centavos.
        monto: u64,
    },
    /// Cancelar una reserva antes de `COMPRAR`.
    Cancelar {
        /// Reserva a liberar.
        reserva: u64,
    },
    /// Usar una entrada para ingresar.
    Validar {
        /// Id del pedido elegido por el molinete.
        id_pedido: String,
        /// Entrada presentada en la puerta.
        entrada: EntradaId,
    },
    /// Pagos y mail dijeron que pueden: se anota el commit de la compra. Interno.
    Confirmar {
        /// Reserva confirmada.
        reserva: u64,
    },
    /// Pagos o mail no pudieron, o no contestaron a tiempo: se anota el abort. Interno.
    Abortar {
        /// Reserva cuya compra se aborta.
        reserva: u64,
    },
    /// Pagos y mail ya hicieron efectiva la decisión: se anota que la compra terminó. Interno.
    Terminar {
        /// Reserva cuya compra terminó.
        reserva: u64,
    },
    /// Se cumplió la duración de la reserva sin que la compraran. Interno.
    Vencer {
        /// Reserva a liberar.
        reserva: u64,
    },
}

impl Pedido {
    /// Convierte un comando en pedido, si es una escritura.
    pub fn desde_comando(comando: &Comando) -> Option<Pedido> {
        match comando {
            Comando::Reservar {
                id_pedido,
                evento,
                cantidad,
            } => Some(Pedido::Reservar {
                id_pedido: id_pedido.clone(),
                evento: *evento,
                cantidad: *cantidad,
            }),
            Comando::Comprar {
                reserva,
                operacion_id,
                email,
                monto,
            } => Some(Pedido::Comprar {
                reserva: *reserva,
                operacion_id: operacion_id.clone(),
                email: email.clone(),
                monto: *monto,
            }),
            Comando::Cancelar { reserva } => Some(Pedido::Cancelar { reserva: *reserva }),
            Comando::Validar { id_pedido, entrada } => Some(Pedido::Validar {
                id_pedido: id_pedido.clone(),
                entrada: *entrada,
            }),
            _ => None,
        }
    }

    /// Decide qué hacer con el pedido sobre el estado actual. `seq` es la secuencia que tendría
    /// la operación si se escribe, `ahora_ms` la hora del sistema, que solo se usa para fechar
    /// la venta, y `duracion_ms` lo que duraría una reserva nueva. `vencida` dice si el líder ya
    /// contó entera la duración de la reserva del pedido: el estado no lo sabe, porque esa
    /// cuenta está solo en la memoria del líder. Las decisiones (asientos, ids, duración) quedan
    /// tomadas acá.
    ///
    /// Antes que nada mira si el pedido es uno repetido: si el estado ya tiene aplicada una
    /// entrada con ese id, no escribe nada y contesta el resultado de esa entrada.
    pub fn decidir(
        &self,
        estado: &EstadoReplicado,
        seq: u64,
        ahora_ms: u64,
        duracion_ms: u64,
        vencida: bool,
    ) -> Decision {
        match self {
            Pedido::Reservar {
                id_pedido,
                evento,
                cantidad,
            } => {
                if let Some((id, r)) = estado.reserva_por_pedido(id_pedido) {
                    traza!(
                        "el pedido {id_pedido} ya hizo la reserva {id}: es el mismo pedido repetido y contesto con ella, sin escribir nada"
                    );
                    return Decision::Responder(Respuesta::reserva(id, r));
                }
                let Some(ev) = estado.evento(*evento) else {
                    return rechazar(format!("evento {evento} inexistente"));
                };
                if *cantidad == 0 {
                    return rechazar("hay que pedir al menos un asiento".to_string());
                }
                let Some(asientos) = ev.sugerir(*cantidad) else {
                    return rechazar(format!(
                        "no hay {cantidad} asientos libres en el evento {evento}"
                    ));
                };
                contar_eleccion(*evento, ev.libres(), &asientos);
                Decision::Escribir(Operacion::Reservar {
                    id_pedido: id_pedido.clone(),
                    evento: *evento,
                    reserva: seq,
                    duracion_ms,
                    asientos,
                })
            }
            Pedido::Comprar {
                reserva,
                operacion_id,
                email,
                monto,
            } => {
                if let Some((id, r)) = estado.reserva_por_operacion(operacion_id) {
                    traza!(
                        "la operación {operacion_id} ya está en el log, en la compra de la reserva {id}: es la misma compra repetida y contesto con su estado, {}, sin escribir nada",
                        r.estado
                    );
                    return Decision::Responder(Respuesta::reserva(id, r));
                }
                let Some(r) = estado.reserva(*reserva) else {
                    return rechazar(format!("reserva {reserva} inexistente"));
                };
                if r.estado != EstadoReserva::Reservada {
                    return rechazar(format!("reserva {reserva} en estado {}", r.estado));
                }
                // la liberación todavía no está en el log, pero el plazo ya se cumplió: no se
                // vende. Lo único que le puede pasar a esta reserva es que se libere
                if vencida {
                    return rechazar(format!("reserva {reserva} vencida"));
                }
                Decision::Escribir(Operacion::Preparar {
                    reserva: *reserva,
                    operacion_id: operacion_id.clone(),
                    email: email.clone(),
                    monto: *monto,
                    en_ms: ahora_ms,
                })
            }
            // solo desde RESERVADA: en PREPARANDO ya se les preguntó a pagos y a mail, y la
            // compra solo la puede deshacer su abort
            Pedido::Cancelar { reserva } => {
                transicion(estado, *reserva, EstadoReserva::Reservada, |r| {
                    Operacion::Liberar {
                        reserva: r,
                        motivo: MotivoLiberacion::Cancelado,
                    }
                })
            }
            Pedido::Validar { id_pedido, entrada } => {
                if !estado.entrada_existe(entrada) {
                    traza!(
                        "la entrada {entrada} no existe: la reserva {} no está vendida o no tiene el asiento {}. La rechazo sin escribir nada",
                        entrada.reserva,
                        entrada.asiento
                    );
                    return Decision::Responder(Respuesta::EntradaInexistente);
                }
                match estado.pedido_que_uso(entrada) {
                    // el mismo molinete repite la lectura que ya entró: es el mismo ingreso
                    Some(anterior) if anterior == id_pedido => {
                        traza!(
                            "la entrada {entrada} ya entró con el pedido {anterior}, que es este mismo: es la misma lectura repetida y contesto OK otra vez, sin escribir nada"
                        );
                        return Decision::Responder(Respuesta::Ok);
                    }
                    Some(anterior) => {
                        traza!(
                            "la entrada {entrada} ya entró con el pedido {anterior}: la rechazo sin escribir nada"
                        );
                        return Decision::Responder(Respuesta::EntradaYaUsada);
                    }
                    None => {}
                }
                traza!(
                    "la entrada {entrada} es de la reserva {}, que está vendida, y todavía no entró: anoto el ingreso",
                    entrada.reserva
                );
                Decision::Escribir(Operacion::Validar {
                    id_pedido: id_pedido.clone(),
                    reserva: entrada.reserva,
                    asiento: entrada.asiento,
                })
            }
            // el commit y el abort salen los dos de PREPARANDO: el primero que se anota es la
            // decisión, y el otro, si llega después, se rechaza
            Pedido::Confirmar { reserva } => {
                transicion(estado, *reserva, EstadoReserva::Preparando, |r| {
                    Operacion::Confirmar {
                        reserva: r,
                        en_ms: ahora_ms,
                    }
                })
            }
            Pedido::Abortar { reserva } => {
                transicion(estado, *reserva, EstadoReserva::Preparando, |r| {
                    Operacion::Abortar { reserva: r }
                })
            }
            Pedido::Terminar { reserva } => {
                let Some(r) = estado.reserva(*reserva) else {
                    return rechazar(format!("reserva {reserva} inexistente"));
                };
                if !r.falta_terminar {
                    return rechazar(format!(
                        "la compra de la reserva {reserva} no tiene nada por terminar"
                    ));
                }
                Decision::Escribir(Operacion::Terminar { reserva: *reserva })
            }
            Pedido::Vencer { reserva } => {
                let Some(r) = estado.reserva(*reserva) else {
                    return rechazar(format!("reserva {reserva} inexistente"));
                };
                if r.estado != EstadoReserva::Reservada {
                    return rechazar(format!("reserva {reserva} en estado {}", r.estado));
                }
                if !vencida {
                    return rechazar(format!("reserva {reserva} todavía no venció"));
                }
                Decision::Escribir(Operacion::Liberar {
                    reserva: *reserva,
                    motivo: MotivoLiberacion::Vencio,
                })
            }
        }
    }
}

/// Decide una transición que solo vale desde un estado dado: si la reserva existe y está en ese
/// estado, escribe la operación que arma `operacion`; si no, rechaza.
fn transicion(
    estado: &EstadoReplicado,
    reserva: u64,
    desde: EstadoReserva,
    operacion: impl Fn(u64) -> Operacion,
) -> Decision {
    let Some(r) = estado.reserva(reserva) else {
        return rechazar(format!("reserva {reserva} inexistente"));
    };
    if r.estado != desde {
        return rechazar(format!("reserva {reserva} en estado {}", r.estado));
    }
    Decision::Escribir(operacion(reserva))
}

/// Cuenta en la traza cómo quedaron elegidos los asientos de una reserva del evento, que tenía
/// `libres` asientos libres. El inventario recorre los asientos en orden de zona, fila y número
/// y busca los primeros libres seguidos en una misma fila; si ninguna fila tiene tantos, toma los
/// primeros libres en ese orden, aunque queden separados.
fn contar_eleccion(evento: u32, libres: usize, asientos: &[AsientoId]) {
    if !traza::activa() {
        return;
    }
    let lista: Vec<String> = asientos.iter().map(ToString::to_string).collect();
    let lista = lista.join(" ");
    let cantidad = asientos.len();
    let juntos = asientos.windows(2).all(|par| {
        par[1].zona == par[0].zona
            && par[1].fila == par[0].fila
            && par[1].numero == par[0].numero + 1
    });
    match asientos.first() {
        Some(_) if cantidad == 1 => traza!(
            "elijo 1 asiento del evento {evento}, que tiene {libres} libres: el primero libre en orden de zona, fila y número es el {lista}"
        ),
        Some(primero) if juntos => traza!(
            "elijo {cantidad} asientos del evento {evento}, que tiene {libres} libres: en orden de zona, fila y número, los primeros {cantidad} libres seguidos en una misma fila están en la zona {}, fila {}: {lista}",
            primero.zona,
            primero.fila
        ),
        _ => traza!(
            "elijo {cantidad} asientos del evento {evento}, que tiene {libres} libres: ninguna fila tiene {cantidad} libres seguidos, así que tomo los primeros libres en orden de zona, fila y número: {lista}"
        ),
    }
}

/// Decisión de no escribir y responder un rechazo con motivo.
fn rechazar(motivo: String) -> Decision {
    Decision::Responder(Respuesta::Rechazado(motivo))
}
