//! El log de un nodo en disco: un archivo de texto al que solo se le agregan líneas. Cada línea
//! es una entrada anotada (`secuencia época operación`, igual que viaja en `REPLICAR`), un
//! registro de commit o una época adoptada. Lo que el nodo sabe al arrancar sale de leerlo de
//! principio a fin.

use crate::entrada_log::EntradaLog;
use crate::linea_log::LineaLog;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;

/// Archivo de log de un nodo, abierto para agregar al final.
pub struct LogDisco {
    /// Archivo abierto en modo append.
    archivo: File,
    /// Ruta, para los mensajes de error.
    ruta: String,
    /// Si las escrituras que lo piden esperan a que el sistema operativo las baje al disco.
    sincronizar: bool,
}

impl LogDisco {
    /// Abre (o crea) el log en `ruta` y devuelve todas las líneas que ya tenía: entradas,
    /// registros de commit y épocas, en el orden del archivo. Crea el directorio si no existe.
    ///
    /// Con `sincronizar` en `false` ninguna escritura espera al disco. Sirve para medir cuánto
    /// cuesta esa espera; un nodo así puede perder lo último que anotó si se apaga la máquina.
    pub fn abrir(ruta: &str, sincronizar: bool) -> Result<(LogDisco, Vec<LineaLog>), String> {
        if let Some(directorio) = Path::new(ruta).parent()
            && !directorio.as_os_str().is_empty()
        {
            fs::create_dir_all(directorio)
                .map_err(|e| format!("no se pudo crear {}: {e}", directorio.display()))?;
        }
        let lineas = match File::open(ruta) {
            Ok(archivo) => leer(BufReader::new(archivo), ruta)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(format!("no se pudo leer {ruta}: {e}")),
        };
        let archivo = OpenOptions::new()
            .create(true)
            .append(true)
            .open(ruta)
            .map_err(|e| format!("no se pudo abrir {ruta} para escribir: {e}"))?;
        Ok((
            LogDisco {
                archivo,
                ruta: ruta.to_string(),
                sincronizar,
            },
            lineas,
        ))
    }

    /// Agrega las líneas al final del archivo, en una sola escritura, así una caída del proceso
    /// no deja una línea a medias. Con `esperar_disco` no vuelve hasta que el sistema operativo
    /// confirma que están en el disco: es lo que hay que pedir antes de contestarle a alguien
    /// por ellas. Sin eso quedan en la memoria del sistema operativo, que sobrevive a una caída
    /// del proceso pero no a un corte de luz.
    pub fn anotar(&mut self, lineas: &[LineaLog], esperar_disco: bool) -> Result<(), String> {
        let texto: String = lineas.iter().map(|linea| format!("{linea}\n")).collect();
        self.archivo
            .write_all(texto.as_bytes())
            .map_err(|e| format!("no se pudo escribir en {}: {e}", self.ruta))?;
        if esperar_disco && self.sincronizar {
            self.archivo
                .sync_data()
                .map_err(|e| format!("no se pudo bajar {} al disco: {e}", self.ruta))?;
        }
        Ok(())
    }
}

/// Las entradas confirmadas del log en `ruta`, en orden. Es lo que puede leer un proceso que no
/// es el nodo, como los reportes: lo que está anotado después del último registro de commit
/// todavía no se sabe si va a quedar, y no lo devuelve.
pub fn leer_confirmadas(ruta: &str) -> Result<Vec<EntradaLog>, String> {
    let archivo = File::open(ruta).map_err(|e| format!("no se pudo abrir {ruta}: {e}"))?;
    let mut entradas: Vec<EntradaLog> = Vec::new();
    let mut confirmado = 0;
    for linea in leer(BufReader::new(archivo), ruta)? {
        match linea {
            LineaLog::Entrada(entrada) => {
                // una entrada con una secuencia que ya estaba reemplaza a esa y a las siguientes
                let posicion = usize::try_from(entrada.seq.saturating_sub(1)).unwrap_or(usize::MAX);
                if entrada.seq == 0 || posicion > entradas.len() || posicion < confirmado {
                    return Err(format!(
                        "{ruta}: la entrada {} está fuera de orden",
                        entrada.seq
                    ));
                }
                entradas.truncate(posicion);
                entradas.push(entrada);
            }
            LineaLog::Commit(seq) => {
                let hasta = usize::try_from(seq).unwrap_or(usize::MAX);
                if hasta > entradas.len() {
                    return Err(format!(
                        "{ruta}: hay un commit de la seq {seq} y el log llega hasta la {}",
                        entradas.len()
                    ));
                }
                confirmado = confirmado.max(hasta);
            }
            LineaLog::Epoca(_) => {}
        }
    }
    entradas.truncate(confirmado);
    Ok(entradas)
}

/// Parsea todas las líneas del archivo, del tipo que sean. Una línea que no se entiende es un
/// error: un log corrupto no se usa a medias.
fn leer(lector: impl BufRead, ruta: &str) -> Result<Vec<LineaLog>, String> {
    let mut lineas = Vec::new();
    for (numero, linea) in lector.lines().enumerate() {
        let linea = linea.map_err(|e| format!("error leyendo {ruta}: {e}"))?;
        if linea.trim().is_empty() {
            continue;
        }
        lineas.push(
            LineaLog::parsear(&linea).map_err(|e| format!("{ruta}, línea {}: {e}", numero + 1))?,
        );
    }
    Ok(lineas)
}
