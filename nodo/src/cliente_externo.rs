//! Cliente de un servicio externo (pagos o mail): una línea de ida y una de vuelta por pedido,
//! con una espera máxima, sobre conexiones que se reusan. Abrir una conexión por pedido dejaba
//! cada socket cerrado en TIME_WAIT y, con muchas compras por segundo, el nodo se quedaba sin
//! puertos locales para hablar con los servicios.
//!
//! Hablar con el servicio es esperar a la red, así que lo hacen tareas: un grupo fijo, cada una
//! dueña de su conexión. Nadie comparte una conexión, y por eso no hay candados. Cada pedido se
//! le encarga a una tarea según una clave, que es el id de la reserva: los pedidos de una misma
//! compra van siempre por la misma conexión, en orden.

use nodo::respuesta_externa::RespuestaExterna;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot};
use tokio::time::timeout;

/// Un pedido para una de las tareas: la línea a mandar y por dónde vuelve el resultado.
type PedidoExterno = (String, oneshot::Sender<Result<RespuestaExterna, String>>);

/// Cliente de un servicio externo de protocolo de texto por líneas.
pub struct ClienteExterno {
    /// Nombre para los mensajes de error.
    nombre: &'static str,
    /// La cola de pedidos de cada tarea del grupo.
    colas: Vec<mpsc::UnboundedSender<PedidoExterno>>,
}

impl ClienteExterno {
    /// Crea el cliente y lanza sus tareas, sin conectar: cada una abre su conexión cuando le
    /// llega el primer pedido. `espera` es el tiempo máximo para conectar y para esperar una
    /// respuesta. Hay que llamarla dentro del runtime.
    pub fn nuevo(
        nombre: &'static str,
        direccion: &str,
        espera: Duration,
        conexiones: usize,
    ) -> Self {
        let colas = (0..conexiones.max(1))
            .map(|_| {
                let (cola, pedidos) = mpsc::unbounded_channel();
                tokio::spawn(atender(nombre, direccion.to_string(), espera, pedidos));
                cola
            })
            .collect();
        ClienteExterno { nombre, colas }
    }

    /// Manda una línea y devuelve la respuesta parseada. Un error acá es de red o de espera
    /// vencida; la indisponibilidad que el servicio informa viene como
    /// `RespuestaExterna::NoDisponible`. Los pedidos con la misma `clave` salen por la misma
    /// conexión.
    pub async fn pedir(&self, clave: u64, linea: &str) -> Result<RespuestaExterna, String> {
        let posicion = usize::try_from(clave % self.colas.len() as u64).unwrap_or(0);
        let (responder, respuesta) = oneshot::channel();
        self.colas[posicion]
            .send((linea.to_string(), responder))
            .map_err(|_| format!("{}: no hay quién atienda el pedido", self.nombre))?;
        respuesta
            .await
            .map_err(|_| format!("{}: el pedido quedó sin respuesta", self.nombre))?
    }
}

/// Una tarea del grupo: atiende de a un pedido por vez con su conexión, que queda abierta entre
/// pedidos.
async fn atender(
    nombre: &'static str,
    direccion: String,
    espera: Duration,
    mut pedidos: mpsc::UnboundedReceiver<PedidoExterno>,
) {
    let mut conexion = None;
    while let Some((linea, responder)) = pedidos.recv().await {
        let resultado = pedir(nombre, &direccion, espera, &mut conexion, &linea).await;
        let _ = responder.send(resultado);
    }
}

/// Hace un pedido con la conexión abierta, si hay, o con una nueva.
///
/// Si la conexión que ya estaba abierta falla, puede ser que el servicio se haya reiniciado y la
/// haya cerrado: se reintenta una vez con una nueva. Repetir el pedido es seguro porque los dos
/// servicios contestan lo mismo a un mensaje repetido con el mismo `operacion_id`. Una conexión
/// que falló no se guarda, porque puede haber quedado a mitad de un intercambio.
async fn pedir(
    nombre: &str,
    direccion: &str,
    espera: Duration,
    conexion: &mut Option<BufReader<TcpStream>>,
    linea: &str,
) -> Result<RespuestaExterna, String> {
    if let Some(mut abierta) = conexion.take()
        && let Ok(respuesta) = intercambiar(nombre, espera, &mut abierta, linea).await
    {
        *conexion = Some(abierta);
        return Ok(respuesta);
    }
    let stream = timeout(espera, TcpStream::connect(direccion))
        .await
        .map_err(|_| format!("{nombre}: no contestó a tiempo al conectar a {direccion}"))?
        .map_err(|e| format!("{nombre}: no se pudo conectar a {direccion}: {e}"))?;
    let _ = stream.set_nodelay(true);
    let mut nueva = BufReader::new(stream);
    let respuesta = intercambiar(nombre, espera, &mut nueva, linea).await?;
    *conexion = Some(nueva);
    Ok(respuesta)
}

/// Manda la línea por la conexión y lee la respuesta, esperando como mucho `espera`.
async fn intercambiar(
    nombre: &str,
    espera: Duration,
    conexion: &mut BufReader<TcpStream>,
    linea: &str,
) -> Result<RespuestaExterna, String> {
    let ida_y_vuelta = async {
        conexion
            .get_mut()
            .write_all(format!("{linea}\n").as_bytes())
            .await
            .map_err(|e| format!("{nombre}: envío: {e}"))?;
        let mut respuesta = String::new();
        let leidos = conexion
            .read_line(&mut respuesta)
            .await
            .map_err(|e| format!("{nombre}: lectura: {e}"))?;
        if leidos == 0 {
            return Err(format!("{nombre}: cerró la conexión sin responder"));
        }
        Ok(RespuestaExterna::parsear(&respuesta))
    };
    timeout(espera, ida_y_vuelta)
        .await
        .map_err(|_| format!("{nombre}: no contestó a tiempo"))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader as BufReaderStd, Write};
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;
    use tokio::runtime::{Builder, Runtime};

    /// Runtime para un test.
    fn runtime() -> Runtime {
        Builder::new_multi_thread()
            .worker_threads(2)
            .enable_io()
            .enable_time()
            .build()
            .unwrap()
    }

    /// Servicio de prueba que responde `READY` a cada línea y cuenta cuántas conexiones aceptó.
    /// Devuelve la dirección y el contador.
    fn servicio() -> (String, Arc<AtomicUsize>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let direccion = listener.local_addr().unwrap().to_string();
        let conexiones = Arc::new(AtomicUsize::new(0));
        let contador = Arc::clone(&conexiones);
        thread::spawn(move || {
            for conexion in listener.incoming().flatten() {
                contador.fetch_add(1, Ordering::SeqCst);
                thread::spawn(move || {
                    let mut escritura = conexion.try_clone().unwrap();
                    for _ in BufReaderStd::new(conexion).lines().map_while(Result::ok) {
                        if escritura.write_all(b"READY\n").is_err() {
                            break;
                        }
                    }
                });
            }
        });
        (direccion, conexiones)
    }

    #[test]
    fn los_pedidos_de_una_misma_compra_usan_una_sola_conexion() {
        let (direccion, conexiones) = servicio();
        runtime().block_on(async {
            let cliente = ClienteExterno::nuevo("prueba", &direccion, Duration::from_secs(2), 4);
            for _ in 0..50 {
                assert_eq!(
                    cliente.pedir(7, "PREPARE op 10").await,
                    Ok(RespuestaExterna::Ready)
                );
            }
        });
        assert_eq!(conexiones.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn muchas_compras_a_la_vez_no_abren_mas_conexiones_que_las_del_grupo() {
        let (direccion, conexiones) = servicio();
        runtime().block_on(async {
            let cliente = Arc::new(ClienteExterno::nuevo(
                "prueba",
                &direccion,
                Duration::from_secs(2),
                4,
            ));
            let tareas: Vec<_> = (0..32u64)
                .map(|compra| {
                    let cliente = Arc::clone(&cliente);
                    tokio::spawn(async move {
                        for _ in 0..25 {
                            assert_eq!(
                                cliente.pedir(compra, "PREPARE op 10").await,
                                Ok(RespuestaExterna::Ready)
                            );
                        }
                    })
                })
                .collect();
            for tarea in tareas {
                tarea.await.unwrap();
            }
        });
        // 800 pedidos: sin reusar habrían sido 800 conexiones
        assert_eq!(conexiones.load(Ordering::SeqCst), 4);
    }

    #[test]
    fn si_el_servicio_cierra_la_conexion_se_reintenta_con_una_nueva() {
        // un servicio que contesta un solo pedido por conexión y la cierra, como uno reiniciado
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let direccion = listener.local_addr().unwrap().to_string();
        thread::spawn(move || {
            for conexion in listener.incoming().flatten() {
                let mut escritura = conexion.try_clone().unwrap();
                let mut linea = String::new();
                if BufReaderStd::new(conexion).read_line(&mut linea).is_ok() {
                    let _ = escritura.write_all(b"FINISHED\n");
                }
            }
        });
        runtime().block_on(async {
            let cliente = ClienteExterno::nuevo("prueba", &direccion, Duration::from_secs(2), 1);
            for _ in 0..5 {
                assert_eq!(
                    cliente.pedir(1, "COMMIT op").await,
                    Ok(RespuestaExterna::Finished)
                );
            }
        });
    }

    #[test]
    fn sin_servicio_el_pedido_falla_con_un_error_de_red() {
        let direccion = {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            listener.local_addr().unwrap().to_string()
        };
        runtime().block_on(async {
            let cliente =
                ClienteExterno::nuevo("prueba", &direccion, Duration::from_millis(500), 2);
            assert!(cliente.pedir(1, "PREPARE op 10").await.is_err());
        });
    }

    #[test]
    fn un_servicio_que_no_contesta_no_deja_esperando_para_siempre() {
        // acepta la conexión y no contesta nunca
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let direccion = listener.local_addr().unwrap().to_string();
        thread::spawn(move || {
            let abiertas: Vec<_> = listener.incoming().flatten().collect();
            drop(abiertas);
        });
        runtime().block_on(async {
            let cliente =
                ClienteExterno::nuevo("prueba", &direccion, Duration::from_millis(200), 1);
            let error = cliente.pedir(1, "PREPARE op 10").await.unwrap_err();
            assert!(error.contains("no contestó a tiempo"), "{error}");
        });
    }
}
