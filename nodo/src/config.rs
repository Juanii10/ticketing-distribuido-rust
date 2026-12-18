//! Configuración de un nodo: su identidad, el resto del cluster y los parámetros del latido.

use crate::direccion_nodo::DireccionNodo;
use crate::estrategia_sincronizacion::EstrategiaSincronizacion;
use std::env;
use std::fs;
use std::time::Duration;

/// Configuración con la que arranca un nodo.
pub struct Config {
    /// Identificador de este nodo; tiene que aparecer en el archivo del cluster.
    pub id: u32,
    /// Todos los nodos del cluster, incluido este.
    pub nodos: Vec<DireccionNodo>,
    /// Período del latido en milisegundos.
    pub latido_ms: u64,
    /// Latidos consecutivos ausentes para dar por caído a un nodo.
    pub latidos_perdidos: u32,
    /// Ruta del archivo con el catálogo de eventos.
    pub eventos: String,
    /// Cuánto dura una reserva antes de vencer, en milisegundos.
    pub reserva_ms: u64,
    /// Dirección del procesador de pagos.
    pub pagos: String,
    /// Dirección del servicio de mail.
    pub mail: String,
    /// Ruta del log en disco de este nodo.
    pub log: String,
    /// Cómo se ponen al día las réplicas atrasadas.
    pub sincronizacion: EstrategiaSincronizacion,
    /// Si el nodo espera al disco antes de contestar por lo que anotó. Apagarlo sirve para medir
    /// cuánto cuesta esa espera y para los tests; un nodo así puede perder lo último que anotó
    /// si se apaga la máquina.
    pub fsync: bool,
    /// Si el nodo imprime la traza paso a paso de lo que hace.
    pub traza: bool,
}

/// Lee un flag que se prende con `si` y se apaga con `no`.
fn si_o_no(flag: &str, valor: &str) -> Result<bool, String> {
    match valor {
        "si" => Ok(true),
        "no" => Ok(false),
        _ => Err(format!("valor inválido para {flag}: {valor}")),
    }
}

/// Convierte `valor` al tipo pedido, indicando el flag en el mensaje de error.
fn parsear<T: std::str::FromStr>(flag: &str, valor: &str) -> Result<T, String> {
    valor
        .parse()
        .map_err(|_| format!("valor inválido para {flag}: {valor}"))
}

impl Config {
    /// Lee `--id`, `--config`, `--eventos`, `--latido-ms`, `--latidos-perdidos`, `--reserva-ms`,
    /// `--pagos`, `--mail`, `--log`, `--sincronizacion`, `--fsync` y `--traza` de los argumentos.
    pub fn desde_args() -> Result<Config, String> {
        let mut id = None;
        let mut ruta = "config/nodos.txt".to_string();
        let mut eventos = None;
        let mut reserva_ms = None;
        let mut pagos = None;
        let mut mail = None;
        let mut log = None;
        let mut sincronizacion = None;
        let mut fsync = true;
        let mut traza = false;
        let mut latido_ms = 300;
        let mut latidos_perdidos = 3;
        let mut args = env::args().skip(1);
        while let Some(flag) = args.next() {
            let valor = args
                .next()
                .ok_or_else(|| format!("falta el valor de {flag}"))?;
            match flag.as_str() {
                "--id" => id = Some(parsear(&flag, &valor)?),
                "--config" => ruta = valor,
                "--eventos" => eventos = Some(valor),
                "--reserva-ms" => reserva_ms = Some(parsear(&flag, &valor)?),
                "--pagos" => pagos = Some(valor),
                "--mail" => mail = Some(valor),
                "--log" => log = Some(valor),
                "--sincronizacion" => {
                    sincronizacion = Some(EstrategiaSincronizacion::parsear(&valor)?)
                }
                "--fsync" => fsync = si_o_no(&flag, &valor)?,
                "--traza" => traza = si_o_no(&flag, &valor)?,
                "--latido-ms" => latido_ms = parsear(&flag, &valor)?,
                "--latidos-perdidos" => latidos_perdidos = parsear(&flag, &valor)?,
                _ => return Err(format!("opción desconocida: {flag}")),
            }
        }
        let id = id.ok_or("falta --id")?;
        let texto =
            fs::read_to_string(&ruta).map_err(|e| format!("no se pudo leer {ruta}: {e}"))?;
        let mut config = Config::desde_texto(id, &texto, latido_ms, latidos_perdidos)?;
        if let Some(eventos) = eventos {
            config.eventos = eventos;
        }
        if let Some(reserva_ms) = reserva_ms {
            config.reserva_ms = reserva_ms;
        }
        if let Some(pagos) = pagos {
            config.pagos = pagos;
        }
        if let Some(mail) = mail {
            config.mail = mail;
        }
        if let Some(log) = log {
            config.log = log;
        }
        if let Some(sincronizacion) = sincronizacion {
            config.sincronizacion = sincronizacion;
        }
        config.fsync = fsync;
        config.traza = traza;
        Ok(config)
    }

    /// Arma la configuración a partir del contenido del archivo del cluster, con el resto de los
    /// valores por defecto. Se ignoran las líneas vacías y las que empiezan con `#`.
    pub fn desde_texto(
        id: u32,
        texto: &str,
        latido_ms: u64,
        latidos_perdidos: u32,
    ) -> Result<Config, String> {
        let nodos = texto
            .lines()
            .map(str::trim)
            .filter(|linea| !linea.is_empty() && !linea.starts_with('#'))
            .map(DireccionNodo::desde_linea)
            .collect::<Result<Vec<_>, _>>()?;
        if nodos.is_empty() {
            return Err("el archivo de configuración no tiene nodos".to_string());
        }
        if !nodos.iter().any(|nodo| nodo.id == id) {
            return Err(format!(
                "el nodo {id} no está en el archivo de configuración"
            ));
        }
        if latido_ms == 0 || latidos_perdidos == 0 {
            return Err(
                "el latido y los latidos perdidos tienen que ser mayores a cero".to_string(),
            );
        }
        Ok(Config {
            id,
            nodos,
            latido_ms,
            latidos_perdidos,
            eventos: "config/eventos.txt".to_string(),
            reserva_ms: 300_000,
            pagos: "127.0.0.1:9000".to_string(),
            mail: "127.0.0.1:9001".to_string(),
            log: format!("datos/nodo-{id}.log"),
            sincronizacion: EstrategiaSincronizacion::Lote(100),
            fsync: true,
            traza: false,
        })
    }

    /// Direcciones de este nodo.
    pub fn propio(&self) -> &DireccionNodo {
        self.nodos
            .iter()
            .find(|nodo| nodo.id == self.id)
            .expect("el id propio se validó al construir la configuración")
    }

    /// Los demás nodos del cluster.
    pub fn pares(&self) -> impl Iterator<Item = &DireccionNodo> {
        self.nodos.iter().filter(|nodo| nodo.id != self.id)
    }

    /// Busca las direcciones de un nodo por su id.
    pub fn nodo(&self, id: u32) -> Option<&DireccionNodo> {
        self.nodos.iter().find(|nodo| nodo.id == id)
    }

    /// Cuántas réplicas tienen que confirmar una entrada para que quede en una mayoría de los
    /// nodos, contando al líder: la mitad de los nodos, redondeada hacia abajo. Con tres nodos es
    /// una réplica y con cinco son dos.
    pub fn confirmaciones_necesarias(&self) -> usize {
        self.nodos.len() / 2
    }

    /// Período del latido.
    pub fn periodo_latido(&self) -> Duration {
        Duration::from_millis(self.latido_ms)
    }

    /// Duración de una reserva.
    pub fn duracion_reserva(&self) -> Duration {
        Duration::from_millis(self.reserva_ms)
    }

    /// Tiempo sin latidos a partir del cual un nodo se considera caído.
    pub fn umbral_caida(&self) -> Duration {
        Duration::from_millis(self.latido_ms * u64::from(self.latidos_perdidos))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Archivo de configuración de prueba con tres nodos y un comentario.
    const TEXTO: &str = "# cluster de prueba\n1 127.0.0.1:7001 127.0.0.1:8001\n\n2 127.0.0.1:7002 127.0.0.1:8002\n3 127.0.0.1:7003 127.0.0.1:8003\n";

    #[test]
    fn lee_los_nodos_y_distingue_el_propio_de_los_pares() {
        let config = Config::desde_texto(2, TEXTO, 300, 3).unwrap();
        assert_eq!(config.nodos.len(), 3);
        assert_eq!(config.propio().nodos, "127.0.0.1:7002");
        let pares: Vec<u32> = config.pares().map(|nodo| nodo.id).collect();
        assert_eq!(pares, vec![1, 3]);
    }

    #[test]
    fn el_umbral_de_caida_es_el_periodo_por_los_latidos_perdidos() {
        let config = Config::desde_texto(1, TEXTO, 200, 4).unwrap();
        assert_eq!(config.umbral_caida(), Duration::from_millis(800));
    }

    /// Archivo de configuración con `n` nodos.
    fn cluster_de(n: u32) -> Config {
        let texto: String = (1..=n)
            .map(|id| format!("{id} 127.0.0.1:{} 127.0.0.1:{}\n", 7000 + id, 8000 + id))
            .collect();
        Config::desde_texto(1, &texto, 300, 3).unwrap()
    }

    #[test]
    fn las_confirmaciones_necesarias_forman_mayoria_con_el_lider() {
        assert_eq!(cluster_de(1).confirmaciones_necesarias(), 0);
        assert_eq!(cluster_de(2).confirmaciones_necesarias(), 1);
        assert_eq!(cluster_de(3).confirmaciones_necesarias(), 1);
        assert_eq!(cluster_de(4).confirmaciones_necesarias(), 2);
        assert_eq!(cluster_de(5).confirmaciones_necesarias(), 2);
        assert_eq!(cluster_de(9).confirmaciones_necesarias(), 4);
    }

    #[test]
    fn rechaza_un_id_que_no_esta_en_el_archivo() {
        assert!(Config::desde_texto(9, TEXTO, 300, 3).is_err());
    }

    #[test]
    fn rechaza_un_archivo_sin_nodos() {
        assert!(Config::desde_texto(1, "# nada\n", 300, 3).is_err());
    }
}
