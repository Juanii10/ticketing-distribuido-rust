//! Entradas del log replicado. Cada una lleva las decisiones ya tomadas por el líder
//! (asientos, ids, duración), así aplicarla es determinista en cualquier nodo. Las que salen
//! de un pedido que el cliente puede repetir llevan además el id de ese pedido.

use crate::motivo_liberacion::MotivoLiberacion;
use inventario::asiento_id::AsientoId;
use std::fmt;

/// Cambio sobre el estado de ventas, una línea de texto por operación.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Operacion {
    /// Retener asientos de un evento por un tiempo.
    Reservar {
        /// Id del pedido del cliente que la creó. Queda en el estado de cada nodo al aplicarla,
        /// para reconocer el mismo pedido si llega de nuevo.
        id_pedido: String,
        /// Evento al que pertenecen los asientos.
        evento: u32,
        /// Id de la reserva; coincide con la secuencia de esta entrada en el log.
        reserva: u64,
        /// Cuánto dura la reserva sin comprar, en milisegundos. No es una hora: el líder la
        /// cuenta con su reloj desde que aplica esta entrada.
        duracion_ms: u64,
        /// Asientos ya elegidos por el líder.
        asientos: Vec<AsientoId>,
    },
    /// Empieza la compra: es la fase 1 del commit en dos fases. Queda anotada antes de
    /// preguntarles a pagos y a mail si pueden.
    Preparar {
        /// Reserva que se está comprando.
        reserva: u64,
        /// Id de la compra elegido por el cliente. Es el que identifica la operación en pagos y
        /// en mail.
        operacion_id: String,
        /// Dirección a la que se manda la entrada.
        email: String,
        /// Monto en centavos.
        monto: u64,
        /// Instante en que el líder registró la compra, en milisegundos UNIX. Lo fija el líder
        /// para que todas las réplicas tengan la misma fecha; lo usan los reportes por período.
        en_ms: u64,
    },
    /// El commit de la compra: pagos y mail dijeron que pueden. Los asientos pasan a vendidos y
    /// ya no hay vuelta atrás.
    Confirmar {
        /// Reserva confirmada.
        reserva: u64,
        /// Instante de la venta, en milisegundos UNIX, fijado por el líder.
        en_ms: u64,
    },
    /// El abort de la compra: pagos o mail no pudieron, o no contestaron a tiempo. Los asientos
    /// se liberan.
    Abortar {
        /// Reserva cuya compra se abortó.
        reserva: u64,
    },
    /// Pagos y mail ya hicieron efectiva la decisión, sea el commit o el abort. A la compra no
    /// le queda nada pendiente.
    Terminar {
        /// Reserva cuya compra terminó.
        reserva: u64,
    },
    /// Liberar los asientos de una reserva que no se llegó a comprar.
    Liberar {
        /// Reserva liberada.
        reserva: u64,
        /// Por qué se libera.
        motivo: MotivoLiberacion,
    },
    /// Una entrada se usó para ingresar: no vuelve a valer.
    Validar {
        /// Id del pedido del molinete que la usó: uno por cada lectura de la entrada.
        id_pedido: String,
        /// Reserva con la que se compró la entrada.
        reserva: u64,
        /// Asiento de la entrada.
        asiento: AsientoId,
    },
    /// No cambia nada. Es la entrada que un líder anota al asumir: cuando una mayoría la tiene,
    /// queda confirmada, y con ella todas las anteriores que el líder nuevo conservaba.
    Vacia,
}

/// Convierte un campo numérico, nombrándolo en el error.
fn campo<T: std::str::FromStr>(nombre: &str, valor: &str) -> Result<T, String> {
    valor
        .parse()
        .map_err(|_| format!("{nombre} inválido: {valor}"))
}

/// Parsea un asiento escrito como `zona-fila-numero`, que es como lo muestra `AsientoId`.
fn parsear_asiento(texto: &str) -> Result<AsientoId, String> {
    let partes: Vec<&str> = texto.split('-').collect();
    let [zona, fila, numero] = partes.as_slice() else {
        return Err(format!("asiento inválido: {texto}"));
    };
    Ok(AsientoId::nuevo(
        campo("zona", zona)?,
        campo("fila", fila)?,
        campo("numero", numero)?,
    ))
}

impl Operacion {
    /// Parsea una operación tal como va en el log y en `REPLICAR`.
    pub fn parsear(linea: &str) -> Result<Operacion, String> {
        let partes: Vec<&str> = linea.split_whitespace().collect();
        match partes.as_slice() {
            [
                "RESERVAR",
                id_pedido,
                evento,
                reserva,
                duracion_ms,
                asientos @ ..,
            ] if !asientos.is_empty() => Ok(Operacion::Reservar {
                id_pedido: id_pedido.to_string(),
                evento: campo("evento", evento)?,
                reserva: campo("reserva", reserva)?,
                duracion_ms: campo("duracion_ms", duracion_ms)?,
                asientos: asientos
                    .iter()
                    .map(|a| parsear_asiento(a))
                    .collect::<Result<_, _>>()?,
            }),
            ["PREPARAR", reserva, operacion_id, email, monto, en_ms] => Ok(Operacion::Preparar {
                reserva: campo("reserva", reserva)?,
                operacion_id: operacion_id.to_string(),
                email: email.to_string(),
                monto: campo("monto", monto)?,
                en_ms: campo("en_ms", en_ms)?,
            }),
            ["CONFIRMAR", reserva, en_ms] => Ok(Operacion::Confirmar {
                reserva: campo("reserva", reserva)?,
                en_ms: campo("en_ms", en_ms)?,
            }),
            ["ABORTAR", reserva] => Ok(Operacion::Abortar {
                reserva: campo("reserva", reserva)?,
            }),
            ["TERMINAR", reserva] => Ok(Operacion::Terminar {
                reserva: campo("reserva", reserva)?,
            }),
            ["LIBERAR", reserva, motivo] => Ok(Operacion::Liberar {
                reserva: campo("reserva", reserva)?,
                motivo: MotivoLiberacion::parsear(motivo)?,
            }),
            ["VALIDAR", id_pedido, reserva, asiento] => Ok(Operacion::Validar {
                id_pedido: id_pedido.to_string(),
                reserva: campo("reserva", reserva)?,
                asiento: parsear_asiento(asiento)?,
            }),
            ["VACIA"] => Ok(Operacion::Vacia),
            _ => Err(format!("operación desconocida: {linea}")),
        }
    }

    /// Reserva sobre la que actúa la operación, si actúa sobre alguna.
    pub fn reserva(&self) -> Option<u64> {
        match self {
            Operacion::Reservar { reserva, .. }
            | Operacion::Preparar { reserva, .. }
            | Operacion::Confirmar { reserva, .. }
            | Operacion::Abortar { reserva }
            | Operacion::Terminar { reserva }
            | Operacion::Liberar { reserva, .. }
            | Operacion::Validar { reserva, .. } => Some(*reserva),
            Operacion::Vacia => None,
        }
    }
}

impl fmt::Display for Operacion {
    /// Escribe la operación como la línea del log, sin el salto de línea final.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Operacion::Reservar {
                id_pedido,
                evento,
                reserva,
                duracion_ms,
                asientos,
            } => {
                write!(f, "RESERVAR {id_pedido} {evento} {reserva} {duracion_ms}")?;
                for asiento in asientos {
                    write!(f, " {asiento}")?;
                }
                Ok(())
            }
            Operacion::Preparar {
                reserva,
                operacion_id,
                email,
                monto,
                en_ms,
            } => write!(
                f,
                "PREPARAR {reserva} {operacion_id} {email} {monto} {en_ms}"
            ),
            Operacion::Confirmar { reserva, en_ms } => write!(f, "CONFIRMAR {reserva} {en_ms}"),
            Operacion::Abortar { reserva } => write!(f, "ABORTAR {reserva}"),
            Operacion::Terminar { reserva } => write!(f, "TERMINAR {reserva}"),
            Operacion::Liberar { reserva, motivo } => write!(f, "LIBERAR {reserva} {motivo}"),
            Operacion::Validar {
                id_pedido,
                reserva,
                asiento,
            } => write!(f, "VALIDAR {id_pedido} {reserva} {asiento}"),
            Operacion::Vacia => write!(f, "VACIA"),
        }
    }
}
