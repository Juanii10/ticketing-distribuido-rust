//! Mide cómo atiende un nodo muchas conexiones abiertas a la vez: memoria, hilos y CPU del
//! proceso del nodo, y la latencia de un `PING` por conexión. El cliente es asíncrono para poder
//! abrir miles de conexiones sin miles de hilos.
//!
//! El nodo atiende cada conexión con una tarea del runtime. Con esta misma medición se
//! compararon antes las alternativas (un hilo por conexión, un pool de hilos y tareas); esos
//! resultados están en `mediciones/`.
//!
//! Primero compilar el nodo: `cargo build --release -p nodo`. Después:
//! `cargo run --release -p carga_nodo --example benchmark_conexiones`
//! (opcional: cantidades de conexiones como argumentos, por ejemplo `1000 10000`).
//! El cliente y el nodo comparten la máquina, así que el cliente también consume CPU.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::sync::Semaphore;
use tokio::time::{sleep, timeout};

/// Cantidades de conexiones por defecto.
const CANTIDADES: [usize; 2] = [1_000, 10_000];
/// Cuántos `PING` manda cada conexión, uno por segundo.
const PINGS: usize = 5;
/// Tiempo máximo de espera de una respuesta; pasado esto la conexión no fue atendida.
const ESPERA: Duration = Duration::from_secs(3);
/// Conexiones que se abren a la vez, para no desbordar la cola de conexiones pendientes.
const APERTURAS_SIMULTANEAS: usize = 200;
/// Desde cuántas conexiones una corrida se considera grande.
const CORRIDA_GRANDE: usize = 5_000;
/// Espera entre corridas grandes. Windows tarda minutos en liberar los puertos temporales
/// de miles de conexiones (error 10048, dirección en uso, si se abren antes).
const PAUSA_PUERTOS: Duration = Duration::from_secs(180);
/// Intentos de conexión por cliente antes de darla por perdida.
const INTENTOS: usize = 3;
/// Puertos del nodo de prueba.
const PUERTO_NODOS: u16 = 27001;
/// Puerto para clientes del nodo de prueba.
const PUERTO_CLIENTES: u16 = 28001;

/// Lo que se lee del proceso del nodo.
#[derive(Clone, Copy)]
struct Recursos {
    /// Memoria residente, en MiB.
    memoria_mib: f64,
    /// Cantidad de hilos del sistema.
    hilos: u64,
    /// Tiempo de CPU acumulado, en segundos.
    cpu_s: f64,
}

/// Lee memoria, hilos y CPU de un proceso. Devuelve `None` si no se pudo.
#[cfg(target_os = "linux")]
fn recursos(pid: u32) -> Option<Recursos> {
    let estado = fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    let campo = |nombre: &str| -> Option<f64> {
        estado
            .lines()
            .find(|l| l.starts_with(nombre))?
            .split_whitespace()
            .nth(1)?
            .parse()
            .ok()
    };
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // lo que sigue al nombre del proceso, que va entre paréntesis
    let resto: Vec<&str> = stat.rsplit_once(')')?.1.split_whitespace().collect();
    let ticks: f64 = resto.get(11)?.parse::<f64>().ok()? + resto.get(12)?.parse::<f64>().ok()?;
    Some(Recursos {
        memoria_mib: campo("VmRSS:")? / 1024.0,
        hilos: campo("Threads:")? as u64,
        cpu_s: ticks / 100.0,
    })
}

/// Lee memoria, hilos y CPU de un proceso con PowerShell. Devuelve `None` si no se pudo.
#[cfg(target_os = "windows")]
fn recursos(pid: u32) -> Option<Recursos> {
    let script = format!(
        "$p = Get-Process -Id {pid}; \"$($p.WorkingSet64) $($p.Threads.Count) $($p.TotalProcessorTime.TotalSeconds)\""
    );
    let salida = Command::new("powershell")
        .args(["-NoProfile", "-Command", &script])
        .output()
        .ok()?;
    let texto = String::from_utf8_lossy(&salida.stdout).replace(',', ".");
    let mut partes = texto.split_whitespace();
    Some(Recursos {
        memoria_mib: partes.next()?.parse::<f64>().ok()? / 1024.0 / 1024.0,
        hilos: partes.next()?.parse().ok()?,
        cpu_s: partes.next()?.parse().ok()?,
    })
}

/// En otros sistemas no se mide el proceso.
#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn recursos(_pid: u32) -> Option<Recursos> {
    None
}

/// Nodo único en un proceso aparte.
struct NodoSolo {
    /// El proceso.
    hijo: Child,
    /// Directorio temporal con la configuración y el log.
    directorio: PathBuf,
}

impl NodoSolo {
    /// Lanza el nodo release.
    fn levantar() -> NodoSolo {
        let exe = std::env::current_exe().expect("no se conoce el ejecutable");
        let binario = exe
            .parent()
            .and_then(|p| p.parent())
            .expect("ruta inesperada")
            .join(format!("nodo{}", std::env::consts::EXE_SUFFIX));
        assert!(
            binario.exists(),
            "falta {}: compilar antes con `cargo build --release -p nodo`",
            binario.display()
        );
        let directorio = std::env::temp_dir().join(format!("conexiones-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directorio);
        fs::create_dir_all(&directorio).unwrap();
        fs::write(
            directorio.join("nodos.txt"),
            format!("1 127.0.0.1:{PUERTO_NODOS} 127.0.0.1:{PUERTO_CLIENTES}\n"),
        )
        .unwrap();
        fs::write(directorio.join("eventos.txt"), "1 Final 10x10\n").unwrap();
        let hijo = Command::new(binario)
            .args(["--id", "1"])
            .args(["--config", directorio.join("nodos.txt").to_str().unwrap()])
            .args([
                "--eventos",
                directorio.join("eventos.txt").to_str().unwrap(),
            ])
            .args(["--log", directorio.join("nodo.log").to_str().unwrap()])
            .args(["--latido-ms", "50", "--latidos-perdidos", "3"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("no se pudo lanzar el nodo");
        NodoSolo { hijo, directorio }
    }
}

impl Drop for NodoSolo {
    fn drop(&mut self) {
        let _ = self.hijo.kill();
        let _ = self.hijo.wait();
        let _ = fs::remove_dir_all(&self.directorio);
    }
}

/// Dirección para clientes del nodo de prueba.
fn direccion() -> String {
    format!("127.0.0.1:{PUERTO_CLIENTES}")
}

/// Manda un `PING` y espera `OK`. Devuelve la latencia, o `None` si no hubo respuesta a tiempo.
async fn ping(
    lectura: &mut tokio::io::Lines<BufReader<tokio::net::tcp::OwnedReadHalf>>,
    escritura: &mut tokio::net::tcp::OwnedWriteHalf,
) -> Option<Duration> {
    let inicio = Instant::now();
    escritura.write_all(b"PING\n").await.ok()?;
    let linea = timeout(ESPERA, lectura.next_line()).await.ok()?.ok()??;
    (linea == "OK").then(|| inicio.elapsed())
}

/// Espera a que el nodo sea líder, que es cuando responde `OK` a `PING`.
async fn esperar_lider() {
    let limite = Instant::now() + Duration::from_secs(20);
    loop {
        if let Ok(stream) = TcpStream::connect(direccion()).await {
            let (lectura, mut escritura) = stream.into_split();
            let mut lectura = BufReader::new(lectura).lines();
            if ping(&mut lectura, &mut escritura).await.is_some() {
                return;
            }
        }
        assert!(Instant::now() < limite, "el nodo no llegó a ser líder");
        sleep(Duration::from_millis(100)).await;
    }
}

/// Resultado de una corrida.
struct Resultado {
    /// Conexiones que se pudieron abrir.
    abiertas: usize,
    /// Segundos que tardó en abrirlas.
    apertura_s: f64,
    /// Recursos con todas las conexiones abiertas y ociosas, menos los del nodo recién lanzado.
    memoria_extra_mib: f64,
    /// Hilos del proceso con las conexiones abiertas.
    hilos: u64,
    /// CPU del nodo durante los `PING`, en segundos.
    cpu_s: f64,
    /// Latencias de los `PING` respondidos, ordenadas.
    latencias: Vec<Duration>,
    /// `PING` enviados.
    enviados: usize,
}

/// Percentil `p` (de 0 a 100) de una lista ordenada, en milisegundos.
fn percentil_ms(ordenadas: &[Duration], p: f64) -> f64 {
    if ordenadas.is_empty() {
        return f64::NAN;
    }
    let indice = ((ordenadas.len() as f64 - 1.0) * p / 100.0).round() as usize;
    ordenadas[indice].as_secs_f64() * 1000.0
}

/// Corre la medición con `cantidad` conexiones.
async fn correr(cantidad: usize) -> Resultado {
    let nodo = NodoSolo::levantar();
    esperar_lider().await;
    let pid = nodo.hijo.id();
    let base = recursos(pid);

    // fase 1: abrir todas las conexiones y dejarlas ociosas
    let inicio = Instant::now();
    let permisos = Arc::new(Semaphore::new(APERTURAS_SIMULTANEAS));
    let mut aperturas = Vec::with_capacity(cantidad);
    for _ in 0..cantidad {
        let permisos = Arc::clone(&permisos);
        aperturas.push(tokio::spawn(async move {
            let _permiso = permisos.acquire().await.map_err(|e| e.to_string())?;
            let mut ultimo_error = String::new();
            // hasta tres intentos, como haría un cliente real ante un rechazo pasajero
            for intento in 0..INTENTOS {
                match timeout(Duration::from_secs(10), TcpStream::connect(direccion())).await {
                    Ok(Ok(stream)) => return Ok((stream, intento)),
                    Ok(Err(e)) => ultimo_error = e.to_string(),
                    Err(_) => ultimo_error = "sin respuesta en 10 s".to_string(),
                }
                sleep(Duration::from_secs(1)).await;
            }
            Err(ultimo_error)
        }));
    }
    let mut conexiones = Vec::with_capacity(cantidad);
    let mut reintentos = 0;
    let mut errores: BTreeMap<String, usize> = BTreeMap::new();
    for apertura in aperturas {
        match apertura.await {
            Ok(Ok((stream, intento))) => {
                reintentos += intento;
                let _ = stream.set_nodelay(true);
                // al cerrar, el cliente manda un RST en vez de un cierre normal: así sus puertos
                // no quedan en TIME_WAIT. Sin esto, 10.000 conexiones por corrida agotan los
                // puertos temporales (en Windows son unos 16.000) y las corridas siguientes no
                // logran abrir todas sus conexiones, lo que falsearía la comparación.
                #[allow(deprecated)]
                let _ = stream.set_linger(Some(Duration::ZERO));
                conexiones.push(stream);
            }
            Ok(Err(error)) => *errores.entry(error).or_default() += 1,
            Err(_) => *errores.entry("tarea abortada".to_string()).or_default() += 1,
        }
    }
    for (error, cuantas) in &errores {
        eprintln!("  no se pudo abrir {cuantas} conexiones: {error}");
    }
    if reintentos > 0 {
        eprintln!("  intentos de conexión repetidos: {reintentos}");
    }
    let apertura_s = inicio.elapsed().as_secs_f64();
    // da tiempo a que el nodo termine de aceptar y de crear lo que cada conexión necesite
    sleep(Duration::from_secs(3)).await;
    let abiertas = conexiones.len();
    let ocioso = recursos(pid);

    // fase 2: cada conexión manda PINGS pings, uno por segundo, desfasadas entre sí
    let cpu_antes = ocioso.map_or(0.0, |r| r.cpu_s);
    let mut tareas = Vec::with_capacity(abiertas);
    for (i, stream) in conexiones.into_iter().enumerate() {
        tareas.push(tokio::spawn(async move {
            let (lectura, mut escritura) = stream.into_split();
            let mut lectura = BufReader::new(lectura).lines();
            sleep(Duration::from_millis((i % 1000) as u64)).await;
            let mut resultados = Vec::with_capacity(PINGS);
            for _ in 0..PINGS {
                resultados.push(ping(&mut lectura, &mut escritura).await);
                sleep(Duration::from_secs(1)).await;
            }
            resultados
        }));
    }
    let mut latencias = Vec::new();
    let mut enviados = 0;
    for tarea in tareas {
        for resultado in tarea.await.unwrap_or_default() {
            enviados += 1;
            if let Some(latencia) = resultado {
                latencias.push(latencia);
            }
        }
    }
    let final_ = recursos(pid);
    latencias.sort_unstable();
    drop(nodo);
    Resultado {
        abiertas,
        apertura_s,
        memoria_extra_mib: match (base, ocioso) {
            (Some(b), Some(o)) => o.memoria_mib - b.memoria_mib,
            _ => f64::NAN,
        },
        hilos: ocioso.map_or(0, |r| r.hilos),
        cpu_s: final_.map_or(0.0, |r| r.cpu_s) - cpu_antes,
        latencias,
        enviados,
    }
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut cantidades: Vec<usize> = args.iter().filter_map(|a| a.parse().ok()).collect();
    if cantidades.is_empty() {
        cantidades = CANTIDADES.to_vec();
    }
    println!(
        "{:<8} {:>7} {:>8} {:>9} {:>11} {:>7} {:>7} {:>9} {:>9} {:>9}",
        "atencion",
        "conex.",
        "abiertas",
        "abrir (s)",
        "+memoria MiB",
        "hilos",
        "CPU s",
        "respondió",
        "p50 ms",
        "p99 ms"
    );
    let mut primera = true;
    for cantidad in cantidades {
        if !primera && cantidad >= CORRIDA_GRANDE {
            // las corridas grandes dejan miles de puertos temporales ocupados un buen rato
            eprintln!(
                "  esperando {} s a que se liberen los puertos temporales",
                PAUSA_PUERTOS.as_secs()
            );
            sleep(PAUSA_PUERTOS).await;
        }
        primera = false;
        let r = correr(cantidad).await;
        println!(
            "{:<8} {:>7} {:>8} {:>9.1} {:>11.1} {:>7} {:>7.1} {:>8.1}% {:>9.2} {:>9.2}",
            "tareas",
            cantidad,
            r.abiertas,
            r.apertura_s,
            r.memoria_extra_mib,
            r.hilos,
            r.cpu_s,
            100.0 * r.latencias.len() as f64 / r.enviados.max(1) as f64,
            percentil_ms(&r.latencias, 50.0),
            percentil_ms(&r.latencias, 99.0),
        );
    }
}
