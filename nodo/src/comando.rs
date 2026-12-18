//! Comandos que un cliente le manda a un nodo, una línea de texto por comando.

use crate::entrada_id::EntradaId;
use std::fmt;

/// Comando de un cliente.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Comando {
    /// Prueba de vida.
    Ping,
    /// Lista los eventos en oferta con sus asientos libres.
    Eventos,
    /// Lista los asientos libres de un evento.
    Asientos {
        /// Evento consultado.
        evento: u32,
    },
    /// Pide una cantidad de asientos de un evento; el líder elige cuáles.
    Reservar {
        /// Id que el cliente elige para el pedido y repite si reintenta.
        id_pedido: String,
        /// Evento del que se reserva.
        evento: u32,
        /// Cuántos asientos, idealmente contiguos.
        cantidad: usize,
    },
    /// Compra una reserva: cobro y envío de la entrada.
    Comprar {
        /// Reserva a comprar.
        reserva: u64,
        /// Id que el cliente elige para la compra y repite si reintenta.
        operacion_id: String,
        /// Dirección a la que se manda la entrada.
        email: String,
        /// Monto en centavos.
        monto: u64,
    },
    /// Libera una reserva que todavía no se empezó a comprar.
    Cancelar {
        /// Reserva a liberar.
        reserva: u64,
    },
    /// Consulta el estado de una reserva.
    Estado {
        /// Reserva consultada.
        reserva: u64,
    },
    /// Usa una entrada para ingresar: la marca como usada en todo el cluster.
    Validar {
        /// Id que el molinete elige para esta lectura de la entrada y repite si reintenta.
        id_pedido: String,
        /// Entrada que se presenta en la puerta.
        entrada: EntradaId,
    },
    /// Consulta cuántas entradas se vendieron de un evento y cuánto se recaudó.
    Analytics {
        /// Evento consultado.
        evento: u32,
    },
}

/// Convierte un campo numérico, nombrándolo en el error.
fn campo<T: std::str::FromStr>(nombre: &str, valor: &str) -> Result<T, String> {
    valor
        .parse()
        .map_err(|_| format!("{nombre} inválido: {valor}"))
}

/// Valida un campo de texto libre, como un id o un mail. Espacios no trae nunca, porque la línea
/// se separa por ellos. Lo que no puede traer es `|`, que es lo que separa las entradas cuando
/// varias viajan juntas entre nodos: estos campos terminan dentro de una entrada del log.
fn texto(nombre: &str, valor: &str) -> Result<String, String> {
    if valor.contains('|') {
        return Err(format!("{nombre} no puede tener el carácter |: {valor}"));
    }
    Ok(valor.to_string())
}

impl Comando {
    /// Parsea una línea del protocolo de clientes.
    pub fn parsear(linea: &str) -> Result<Comando, String> {
        let partes: Vec<&str> = linea.split_whitespace().collect();
        match partes.as_slice() {
            ["PING"] => Ok(Comando::Ping),
            ["EVENTOS"] => Ok(Comando::Eventos),
            ["ASIENTOS", evento] => Ok(Comando::Asientos {
                evento: campo("evento", evento)?,
            }),
            ["RESERVAR", id_pedido, evento, cantidad] => Ok(Comando::Reservar {
                id_pedido: texto("id de pedido", id_pedido)?,
                evento: campo("evento", evento)?,
                cantidad: campo("cantidad", cantidad)?,
            }),
            ["COMPRAR", reserva, operacion_id, email, monto] => Ok(Comando::Comprar {
                reserva: campo("reserva", reserva)?,
                operacion_id: texto("operacion_id", operacion_id)?,
                email: texto("email", email)?,
                monto: campo("monto", monto)?,
            }),
            ["CANCELAR", reserva] => Ok(Comando::Cancelar {
                reserva: campo("reserva", reserva)?,
            }),
            ["ESTADO", reserva] => Ok(Comando::Estado {
                reserva: campo("reserva", reserva)?,
            }),
            ["VALIDAR", id_pedido, entrada] => Ok(Comando::Validar {
                id_pedido: texto("id de pedido", id_pedido)?,
                entrada: EntradaId::parsear(entrada)?,
            }),
            ["ANALYTICS", evento] => Ok(Comando::Analytics {
                evento: campo("evento", evento)?,
            }),
            _ => Err(format!("comando desconocido: {linea}")),
        }
    }

    /// Si el comando cambia el estado y tiene que pasar por el hilo escritor.
    pub fn es_escritura(&self) -> bool {
        matches!(
            self,
            Comando::Reservar { .. }
                | Comando::Comprar { .. }
                | Comando::Cancelar { .. }
                | Comando::Validar { .. }
        )
    }
}

impl fmt::Display for Comando {
    /// Escribe el comando como la línea del protocolo, sin el salto de línea final.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Comando::Ping => write!(f, "PING"),
            Comando::Eventos => write!(f, "EVENTOS"),
            Comando::Asientos { evento } => write!(f, "ASIENTOS {evento}"),
            Comando::Reservar {
                id_pedido,
                evento,
                cantidad,
            } => write!(f, "RESERVAR {id_pedido} {evento} {cantidad}"),
            Comando::Comprar {
                reserva,
                operacion_id,
                email,
                monto,
            } => write!(f, "COMPRAR {reserva} {operacion_id} {email} {monto}"),
            Comando::Cancelar { reserva } => write!(f, "CANCELAR {reserva}"),
            Comando::Estado { reserva } => write!(f, "ESTADO {reserva}"),
            Comando::Validar { id_pedido, entrada } => write!(f, "VALIDAR {id_pedido} {entrada}"),
            Comando::Analytics { evento } => write!(f, "ANALYTICS {evento}"),
        }
    }
}
