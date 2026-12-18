//! Atención de conexiones TCP del mock de mail. Una tarea acepta las conexiones y hay una tarea
//! por conexión: lo que hace cada una es esperar el próximo mensaje del coordinador.

use crate::config::Config;
use common::participante::Participante;
use common::prng::Prng;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Mutex;

/// Acepta las conexiones y lanza una tarea por cada una.
pub async fn correr(
    listener: TcpListener,
    config: Arc<Config>,
    participante: Arc<Mutex<Participante>>,
    prng: Arc<Prng>,
) {
    loop {
        match listener.accept().await {
            Ok((conexion, _)) => {
                tokio::spawn(atender_cliente(
                    conexion,
                    Arc::clone(&config),
                    Arc::clone(&participante),
                    Arc::clone(&prng),
                ));
            }
            // sin descriptores libres, por ejemplo: se espera un momento y se sigue aceptando
            Err(_) => tokio::time::sleep(Duration::from_millis(10)).await,
        }
    }
}

/// Atiende una conexión: lee un mensaje por línea y responde una línea por mensaje.
async fn atender_cliente(
    conexion: TcpStream,
    config: Arc<Config>,
    participante: Arc<Mutex<Participante>>,
    prng: Arc<Prng>,
) {
    let _ = conexion.set_nodelay(true);
    let (lectura, mut escritura) = conexion.into_split();
    let mut lineas = BufReader::new(lectura).lines();
    while let Ok(Some(linea)) = lineas.next_line().await {
        let respuesta = procesar_linea(&linea, &config, &participante, &prng).await;
        if escritura
            .write_all(format!("{respuesta}\n").as_bytes())
            .await
            .is_err()
        {
            break;
        }
    }
}

/// Toma el candado del participante y corre `paso` con él. Mientras se tiene, la operación se
/// decide, se anota en el log y se imprime sin que otro mensaje se meta en el medio. El candado
/// es el de Tokio, así que una tarea que espera su turno se duerme sin ocupar un hilo. El paso
/// corre con `spawn_blocking` porque anotar en el log espera al disco (`sync_data`) y eso
/// bloquea; es lo mismo que hace `tokio::fs` por dentro. Si el paso entra en pánico se contesta
/// `ERR NO_DISPONIBLE`, igual que cuando no se puede anotar.
async fn con_participante<F>(participante: &Arc<Mutex<Participante>>, paso: F) -> String
where
    F: FnOnce(&mut Participante) -> String + Send + 'static,
{
    let mut tomado = Arc::clone(participante).lock_owned().await;
    tokio::task::spawn_blocking(move || paso(&mut tomado))
        .await
        .unwrap_or_else(|_| "ERR NO_DISPONIBLE".to_string())
}

/// Simula lo que le pasa a un mensaje antes de atenderlo: con la probabilidad configurada el
/// servicio no está disponible, y si no tarda la latencia configurada. Devuelve si hay que
/// atenderlo.
async fn llega(mensaje: &str, operacion: &str, config: &Config, prng: &Prng) -> bool {
    if prng.siguiente_porcentaje() < config.prob_caida {
        println!("[mock_mail] {mensaje} op={operacion} -> NO_DISPONIBLE (falla simulada)");
        return false;
    }
    if config.latencia_ms > 0 {
        tokio::time::sleep(Duration::from_millis(config.latencia_ms)).await;
    }
    true
}

/// Interpreta un mensaje del coordinador y devuelve la respuesta. Con el `PREPARE` guarda el
/// mail a mandar, o lo rechaza si la dirección no sirve; con el `COMMIT` lo envía y con el
/// `ABORT` lo descarta. Un mensaje repetido se contesta igual que la primera vez y no vuelve a
/// hacer nada.
async fn procesar_linea(
    linea: &str,
    config: &Config,
    participante: &Arc<Mutex<Participante>>,
    prng: &Prng,
) -> String {
    let partes: Vec<&str> = linea.split_whitespace().collect();
    match partes.as_slice() {
        ["PREPARE", operacion, email, entradas @ ..] if !entradas.is_empty() => {
            if !llega("PREPARE", operacion, config, prng).await {
                return "ERR NO_DISPONIBLE".to_string();
            }
            let datos = format!("{email} {}", entradas.join(" "));
            let (operacion, email, entradas) =
                (operacion.to_string(), email.to_string(), entradas.join(","));
            con_participante(participante, move |participante| {
                let (respuesta, repetida) =
                    participante.preparar(&operacion, &datos, || email.contains('@'));
                println!(
                    "[mock_mail] PREPARE op={operacion} email={email} entradas={entradas} -> {respuesta} (repetida={repetida})"
                );
                respuesta.to_string()
            })
            .await
        }
        ["COMMIT", operacion] => {
            if !llega("COMMIT", operacion, config, prng).await {
                return "ERR NO_DISPONIBLE".to_string();
            }
            let operacion = operacion.to_string();
            con_participante(participante, move |participante| {
                let (respuesta, repetida) = participante.commit(&operacion);
                let (email, entradas) = participante
                    .datos(&operacion)
                    .and_then(|datos| datos.split_once(' '))
                    .unwrap_or(("?", "?"));
                println!(
                    "[mock_mail] COMMIT op={operacion} email={email} entradas={} -> {respuesta} (repetida={repetida})",
                    entradas.replace(' ', ",")
                );
                respuesta.to_string()
            })
            .await
        }
        ["ABORT", operacion] => {
            if !llega("ABORT", operacion, config, prng).await {
                return "ERR NO_DISPONIBLE".to_string();
            }
            let operacion = operacion.to_string();
            con_participante(participante, move |participante| {
                let (respuesta, repetida) = participante.abort(&operacion);
                println!("[mock_mail] ABORT op={operacion} -> {respuesta} (repetida={repetida})");
                respuesta.to_string()
            })
            .await
        }
        _ => "ERR COMANDO_INVALIDO".to_string(),
    }
}
