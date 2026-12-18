//! Lo que tienen en común pagos y mail como participantes del commit en dos fases: qué contestó
//! cada uno a cada operación y el log en disco donde lo anota antes de contestar.
//!
//! El log es un archivo de texto con una línea por paso, en el orden en que pasaron:
//!
//! ```text
//! READY <operacion-id> <datos>
//! RECHAZADO <operacion-id> <datos>
//! COMMIT <operacion-id>
//! ABORT <operacion-id>
//! ```
//!
//! Los datos son lo que el servicio necesita para hacer efectiva la operación: el monto en
//! pagos, la dirección y las entradas en mail. Al arrancar se relee el archivo entero, así que un
//! participante que se cae después de decir `READY` lo sigue sabiendo cuando vuelve.

use crate::estado_operacion::EstadoOperacion;
use crate::respuesta_participante::RespuestaParticipante;
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::Path;

/// El estado de un participante. No se comparte solo: quien lo usa desde varios hilos lo pone
/// detrás de un candado, y así cada mensaje se decide, se anota y se contesta sin que otro se
/// meta en el medio.
pub struct Participante {
    /// En qué quedó cada operación, por su id.
    operaciones: HashMap<String, EstadoOperacion>,
    /// Los datos con los que llegó el `PREPARE` de cada operación.
    datos: HashMap<String, String>,
    /// El log, abierto para agregar al final.
    log: File,
}

impl Participante {
    /// Abre el log de `ruta`, o lo crea si no existe, y arma el estado con lo que tiene anotado.
    pub fn abrir(ruta: &str) -> Result<Participante, String> {
        if let Some(directorio) = Path::new(ruta).parent()
            && !directorio.as_os_str().is_empty()
        {
            fs::create_dir_all(directorio)
                .map_err(|e| format!("no se pudo crear {}: {e}", directorio.display()))?;
        }
        let texto = match fs::read_to_string(ruta) {
            Ok(texto) => texto,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(format!("no se pudo leer {ruta}: {e}")),
        };
        // una línea sin su salto final quedó a medias por una caída: no se llegó a contestar
        // por ella, así que se descarta
        let completo = texto.rfind('\n').map_or(0, |fin| fin + 1);
        let log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(ruta)
            .map_err(|e| format!("no se pudo abrir {ruta} para escribir: {e}"))?;
        if completo < texto.len() {
            log.set_len(completo as u64)
                .map_err(|e| format!("no se pudo recortar {ruta}: {e}"))?;
        }
        let mut participante = Participante {
            operaciones: HashMap::new(),
            datos: HashMap::new(),
            log,
        };
        for linea in texto[..completo].lines() {
            participante
                .releer(linea)
                .map_err(|e| format!("el log {ruta} no se pudo releer: {e}"))?;
        }
        Ok(participante)
    }

    /// Aplica una línea del log al estado, sin volver a anotarla.
    fn releer(&mut self, linea: &str) -> Result<(), String> {
        let mut partes = linea.splitn(3, ' ');
        let paso = partes.next().unwrap_or_default();
        let operacion = partes
            .next()
            .filter(|operacion| !operacion.is_empty())
            .ok_or_else(|| format!("línea sin operación: {linea}"))?;
        let datos = partes.next().unwrap_or_default();
        match paso {
            "READY" => self.recordar(operacion, EstadoOperacion::Lista, datos),
            "RECHAZADO" => self.recordar(operacion, EstadoOperacion::Rechazada, datos),
            "COMMIT" => {
                self.operaciones
                    .insert(operacion.to_string(), EstadoOperacion::Hecha);
            }
            "ABORT" => self.deshacer(operacion),
            _ => return Err(format!("línea desconocida: {linea}")),
        }
        Ok(())
    }

    /// Guarda lo que se contestó al `PREPARE` de una operación y los datos con los que llegó.
    fn recordar(&mut self, operacion: &str, estado: EstadoOperacion, datos: &str) {
        self.operaciones.insert(operacion.to_string(), estado);
        self.datos.insert(operacion.to_string(), datos.to_string());
    }

    /// Deja la operación deshecha, recordando si había llegado a decir `READY`.
    fn deshacer(&mut self, operacion: &str) {
        let estaba_lista = self.operaciones.get(operacion) == Some(&EstadoOperacion::Lista);
        self.operaciones.insert(
            operacion.to_string(),
            EstadoOperacion::Deshecha { estaba_lista },
        );
    }

    /// Agrega una línea al log y espera a que esté en el disco.
    fn anotar(&mut self, linea: &str) -> Result<(), String> {
        self.log
            .write_all(format!("{linea}\n").as_bytes())
            .and_then(|()| self.log.sync_data())
            .map_err(|e| format!("no se pudo anotar en el log: {e}"))
    }

    /// Fase 1. Si la operación es nueva, `puede` dice si se puede hacer; se anota la respuesta
    /// con los datos y se contesta `READY` o `RECHAZADO`. Si ya se había preparado se contesta
    /// lo mismo que esa vez, sin llamar a `puede` ni anotar nada. Una operación que llegó a
    /// abortarse sin haberse preparado se rechaza. El booleano dice si el mensaje era repetido.
    pub fn preparar(
        &mut self,
        operacion: &str,
        datos: &str,
        puede: impl FnOnce() -> bool,
    ) -> (RespuestaParticipante, bool) {
        if let Some(estado) = self.operaciones.get(operacion) {
            let lista = match estado {
                EstadoOperacion::Lista | EstadoOperacion::Hecha => true,
                EstadoOperacion::Rechazada => false,
                EstadoOperacion::Deshecha { estaba_lista } => *estaba_lista,
            };
            let respuesta = if lista {
                RespuestaParticipante::Ready
            } else {
                RespuestaParticipante::Rechazado
            };
            return (respuesta, true);
        }
        let (paso, estado, respuesta) = if puede() {
            (
                "READY",
                EstadoOperacion::Lista,
                RespuestaParticipante::Ready,
            )
        } else {
            (
                "RECHAZADO",
                EstadoOperacion::Rechazada,
                RespuestaParticipante::Rechazado,
            )
        };
        if self.anotar(&format!("{paso} {operacion} {datos}")).is_err() {
            return (RespuestaParticipante::Error("NO_DISPONIBLE"), false);
        }
        self.recordar(operacion, estado, datos);
        (respuesta, false)
    }

    /// Fase 2, commit: hace efectiva una operación que había dicho `READY`. Repetido, contesta
    /// `FINISHED` de nuevo sin volver a hacerla. El booleano dice si el mensaje era repetido.
    pub fn commit(&mut self, operacion: &str) -> (RespuestaParticipante, bool) {
        match self.operaciones.get(operacion) {
            Some(EstadoOperacion::Hecha) => (RespuestaParticipante::Finished, true),
            Some(EstadoOperacion::Lista) => {
                if self.anotar(&format!("COMMIT {operacion}")).is_err() {
                    return (RespuestaParticipante::Error("NO_DISPONIBLE"), false);
                }
                self.operaciones
                    .insert(operacion.to_string(), EstadoOperacion::Hecha);
                (RespuestaParticipante::Finished, false)
            }
            Some(EstadoOperacion::Deshecha { .. }) => {
                (RespuestaParticipante::Error("YA_ABORTADA"), true)
            }
            Some(EstadoOperacion::Rechazada) | None => {
                (RespuestaParticipante::Error("NO_PREPARADA"), false)
            }
        }
    }

    /// Fase 2, abort: deshace lo que la operación tuviera reservado. Vale también para una
    /// operación que se había rechazado o que nunca llegó: queda anotada como abortada, y un
    /// `PREPARE` que llegue después se rechaza. El booleano dice si el mensaje era repetido.
    pub fn abort(&mut self, operacion: &str) -> (RespuestaParticipante, bool) {
        match self.operaciones.get(operacion) {
            Some(EstadoOperacion::Deshecha { .. }) => (RespuestaParticipante::Finished, true),
            Some(EstadoOperacion::Hecha) => (RespuestaParticipante::Error("YA_CONFIRMADA"), true),
            _ => {
                if self.anotar(&format!("ABORT {operacion}")).is_err() {
                    return (RespuestaParticipante::Error("NO_DISPONIBLE"), false);
                }
                self.deshacer(operacion);
                (RespuestaParticipante::Finished, false)
            }
        }
    }

    /// En qué quedó una operación, si se supo algo de ella.
    pub fn estado(&self, operacion: &str) -> Option<EstadoOperacion> {
        self.operaciones.get(operacion).copied()
    }

    /// Los datos con los que llegó el `PREPARE` de una operación.
    pub fn datos(&self, operacion: &str) -> Option<&str> {
        self.datos.get(operacion).map(String::as_str)
    }
}
