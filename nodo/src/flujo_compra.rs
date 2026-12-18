//! El flujo de una compra después de `COMPRAR`: un commit en dos fases en el que el líder es el
//! coordinador y pagos y mail son los participantes. En la fase 1 les pregunta a los dos si
//! pueden; con las dos respuestas anota el commit o el abort, y en la fase 2 les avisa lo que se
//! decidió hasta que contestan.
//!
//! Acá no se guarda nada ni se anota nada. Cada paso mira en qué quedó la reserva, habla con los
//! servicios y le pide al actor que anote el resultado: el actor es el que escribe en el log, y
//! lo que sigue sale recién cuando esa entrada está confirmada. Por eso una compra se puede
//! seguir desde cualquier punto, por la conexión del cliente, por la tarea que retoma lo
//! pendiente, por un cliente que repite el `COMPRAR` o por otro nodo que pasó a ser líder.

use crate::cliente_externo::ClienteExterno;
use crate::compra_en_curso::CompraEnCurso;
use crate::direccion_actor::DireccionActor;
use nodo::config::Config;
use nodo::estado_reserva::EstadoReserva;
use nodo::pedido::Pedido;
use nodo::reserva::Reserva;
use nodo::respuesta::Respuesta;
use nodo::respuesta_externa::RespuestaExterna;
use nodo::traza;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// Cuánto se espera el `READY` de un servicio antes de abortar la compra.
const ESPERA_PREPARE: Duration = Duration::from_secs(3);
/// Veces seguidas que se manda el `COMMIT` o el `ABORT` a un servicio que no contesta antes de
/// dejarlo para la revisión siguiente de las compras pendientes.
const INTENTOS: u32 = 3;
/// Espera entre un intento y el siguiente.
const ESPERA: Duration = Duration::from_millis(100);
/// Cuánto se espera la respuesta de un servicio a un mensaje.
const ESPERA_SERVICIO: Duration = Duration::from_secs(2);
/// Conexiones que se mantienen con cada servicio externo.
const CONEXIONES: usize = 16;

/// Lo que hace falta para llevar una compra hasta el final.
pub struct FlujoCompra {
    /// Id del nodo, para lo que imprime.
    id: u32,
    /// El actor del nodo, para leer la reserva y pedirle que anote cada paso.
    actor: DireccionActor,
    /// Procesador de pagos.
    pagos: ClienteExterno,
    /// Servicio de mail.
    mail: ClienteExterno,
    /// Cuántas conexiones de cliente siguen cada compra en este nodo, por reserva. La revisión de
    /// compras a medias se saltea esas: ya hay quien las lleva. Solo vive en memoria, así que un
    /// líder nuevo arranca sin ninguna y retoma enseguida las que dejó el anterior.
    seguidas: Arc<Mutex<HashMap<u64, usize>>>,
}

impl FlujoCompra {
    /// Arma el flujo con los clientes de los servicios externos de la configuración. Lanza las
    /// tareas que les hablan, así que hay que llamarla dentro del runtime.
    pub fn nuevo(config: &Config, actor: DireccionActor) -> Self {
        FlujoCompra {
            id: config.id,
            actor,
            pagos: ClienteExterno::nuevo("pagos", &config.pagos, ESPERA_SERVICIO, CONEXIONES),
            mail: ClienteExterno::nuevo("mail", &config.mail, ESPERA_SERVICIO, CONEXIONES),
            seguidas: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Anota que una conexión de cliente sigue la compra de `reserva`, hasta que se suelte la
    /// marca que devuelve.
    pub fn seguir(&self, reserva: u64) -> CompraEnCurso {
        CompraEnCurso::nueva(reserva, Arc::clone(&self.seguidas))
    }

    /// Si alguna conexión de cliente está siguiendo la compra de `reserva`.
    pub fn la_sigue_un_cliente(&self, reserva: u64) -> bool {
        self.seguidas
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains_key(&reserva)
    }

    /// Sigue una compra desde donde esté hasta donde se pueda: la decide si no estaba decidida y
    /// después les avisa la decisión a los servicios.
    pub async fn continuar(&self, id: u64) {
        self.decidir(id).await;
        self.terminar(id).await;
    }

    /// Fase 1: si la reserva está en `PREPARANDO`, les manda el `PREPARE` a pagos y a mail a la
    /// vez y, según lo que contesten, pide que se anote el commit o el abort. Devuelve lo que se
    /// le contesta al cliente cuando la decisión ya está confirmada: la reserva `CONFIRMADA`, o el
    /// rechazo con el motivo si se abortó. Si no se pudo anotar, devuelve por qué. Si la compra ya
    /// estaba decidida no manda nada y devuelve cómo está la reserva, que es lo que recibe quien
    /// repite el `COMPRAR`.
    pub async fn decidir(&self, id: u64) -> Respuesta {
        let reserva = match self.actor.reserva(id).await {
            Ok(reserva) => reserva,
            Err(respuesta) => return respuesta,
        };
        if reserva.estado != EstadoReserva::Preparando {
            return Respuesta::reserva(id, &reserva);
        }
        let preparada = self.preparar(id, &reserva).await;
        let pedido = match preparada {
            Ok(()) => Pedido::Confirmar { reserva: id },
            Err(_) => Pedido::Abortar { reserva: id },
        };
        match self.actor.pedido(pedido).await {
            // otra tarea que seguía la misma compra anotó la decisión antes: vale esa
            Respuesta::Rechazado(_) => match self.actor.reserva(id).await {
                Ok(reserva) => Respuesta::reserva(id, &reserva),
                Err(respuesta) => respuesta,
            },
            // la decisión quedó anotada; si fue el abort, los asientos ya están libres y al
            // cliente se le contesta el rechazo
            respuesta @ Respuesta::Reserva { .. } => match preparada {
                Ok(()) => respuesta,
                Err(motivo) => Respuesta::Rechazado(format!("compra abortada: {motivo}")),
            },
            respuesta => respuesta,
        }
    }

    /// Fase 2: si la compra ya se decidió y no terminó, manda el `COMMIT` o el `ABORT` primero a
    /// pagos y, cuando contestó, a mail. Con las dos respuestas pide que se anote que terminó. Si
    /// un servicio no contesta la deja como está: la tarea que retoma lo pendiente la vuelve a
    /// seguir, y así el mensaje se repite hasta que contesten los dos.
    pub async fn terminar(&self, id: u64) {
        let Ok(reserva) = self.actor.reserva(id).await else {
            return;
        };
        let Some(pago) = reserva.pago.as_ref().filter(|_| reserva.falta_terminar) else {
            return;
        };
        let mensaje = match reserva.estado {
            EstadoReserva::Confirmada => "COMMIT",
            _ => "ABORT",
        };
        let linea = format!("{mensaje} {}", pago.operacion_id);
        // el orden importa con el commit: mail no entrega nada hasta que pagos cobró
        if self.avisar(&self.pagos, "pagos", id, &linea).await
            && self.avisar(&self.mail, "mail", id, &linea).await
        {
            self.actor.pedido(Pedido::Terminar { reserva: id }).await;
        }
    }

    /// Les manda el `PREPARE` a los dos servicios a la vez y espera las dos respuestas. Si alguno
    /// no contestó `READY`, devuelve qué pasó, mirando primero a pagos y después a mail.
    async fn preparar(&self, id: u64, reserva: &Reserva) -> Result<(), String> {
        let Some(pago) = &reserva.pago else {
            return Err("la reserva no tiene los datos de la compra".to_string());
        };
        let a_pagos = format!("PREPARE {} {}", pago.operacion_id, pago.monto);
        let a_mail = format!(
            "PREPARE {} {} {}",
            pago.operacion_id,
            pago.email,
            reserva.entradas(id).join(" ")
        );
        let (pagos, mail) = tokio::join!(
            self.preguntar(&self.pagos, "pagos", id, &a_pagos),
            self.preguntar(&self.mail, "mail", id, &a_mail)
        );
        pagos.and(mail)
    }

    /// Manda el `PREPARE` a un servicio y espera su respuesta como mucho `ESPERA_PREPARE`. Si el
    /// servicio no está disponible o falla la red lo repite mientras dure la espera. Si no contestó
    /// `READY`, devuelve qué pasó: un `RECHAZADO`, una respuesta que no se entiende o el silencio
    /// valen lo mismo, que no se puede seguir.
    async fn preguntar(
        &self,
        servicio: &ClienteExterno,
        nombre: &str,
        reserva: u64,
        linea: &str,
    ) -> Result<(), String> {
        traza!("llamo a {nombre}: {linea}");
        let mensaje = mensaje_y_operacion(linea);
        let hasta_que_conteste = async {
            loop {
                if let Some(respuesta) = self.intentar(servicio, reserva, linea).await {
                    return respuesta;
                }
                tokio::time::sleep(ESPERA).await;
            }
        };
        match tokio::time::timeout(ESPERA_PREPARE, hasta_que_conteste).await {
            Ok(RespuestaExterna::Ready) => {
                traza!("{nombre} contestó el {mensaje}: READY");
                Ok(())
            }
            Ok(respuesta) => {
                traza!("{nombre} contestó el {mensaje}: {respuesta}");
                Err(format!("{nombre} contestó {respuesta}"))
            }
            Err(_) => {
                traza!("{nombre} no contestó el {mensaje} a tiempo");
                Err(format!("{nombre} no contestó a tiempo"))
            }
        }
    }

    /// Manda el `COMMIT` o el `ABORT` a un servicio hasta `INTENTOS` veces. Devuelve si contestó
    /// `FINISHED`.
    async fn avisar(
        &self,
        servicio: &ClienteExterno,
        nombre: &str,
        reserva: u64,
        linea: &str,
    ) -> bool {
        traza!("llamo a {nombre}: {linea}");
        let mensaje = mensaje_y_operacion(linea);
        for intento in 1..=INTENTOS {
            match self.intentar(servicio, reserva, linea).await {
                Some(RespuestaExterna::Finished) => {
                    traza!("{nombre} contestó el {mensaje}: FINISHED");
                    return true;
                }
                Some(otra) => {
                    println!(
                        "[nodo {}] reserva {reserva}: {nombre} respondió {otra} a {linea}",
                        self.id
                    );
                    return false;
                }
                None if intento < INTENTOS => tokio::time::sleep(ESPERA).await,
                None => {}
            }
        }
        traza!("{nombre} no contestó el {mensaje}: la compra queda pendiente");
        false
    }

    /// Manda una línea a un servicio una vez. `None` si el servicio dice que no está disponible
    /// o si falla la red: en los dos casos se puede repetir.
    async fn intentar(
        &self,
        servicio: &ClienteExterno,
        reserva: u64,
        linea: &str,
    ) -> Option<RespuestaExterna> {
        match servicio.pedir(reserva, linea).await {
            Ok(respuesta) if respuesta.es_transitoria() => None,
            Ok(respuesta) => Some(respuesta),
            Err(error) => {
                println!("[nodo {}] {error}", self.id);
                None
            }
        }
    }
}

/// El mensaje y el `operacion_id` de una línea para un servicio (`PREPARE op-1`), para que en la
/// traza se sepa de qué compra es cada respuesta.
fn mensaje_y_operacion(linea: &str) -> String {
    linea
        .split_whitespace()
        .take(2)
        .collect::<Vec<_>>()
        .join(" ")
}
