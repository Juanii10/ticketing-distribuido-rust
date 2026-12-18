//! Configuración del generador: a qué nodos pegarle, cuántos clientes, cuántos pedidos y cuál.

use std::env;
use std::time::{SystemTime, UNIX_EPOCH};

/// Parámetros de una corrida de carga.
pub struct Config {
    /// Direcciones de clientes de los nodos; se prueba la primera y se siguen las redirecciones.
    pub nodos: Vec<String>,
    /// Cantidad de clientes concurrentes, cada uno con su conexión.
    pub clientes: usize,
    /// Pedidos que hace cada cliente, en serie, por la misma conexión.
    pub pedidos: usize,
    /// Línea que manda cada pedido. Donde dice `{id}` va el id de ese pedido.
    pub comando: String,
    /// Con qué empiezan los ids de pedido de esta corrida: la hora en que arrancó, para que no
    /// se repitan los de otra corrida contra el mismo cluster.
    pub corrida: String,
}

/// Convierte `valor` al tipo pedido, indicando el flag en el mensaje de error.
fn parsear<T: std::str::FromStr>(flag: &str, valor: &str) -> Result<T, String> {
    valor
        .parse()
        .map_err(|_| format!("valor inválido para {flag}: {valor}"))
}

impl Config {
    /// Lee `--nodos`, `--clientes`, `--pedidos` y `--comando` de los argumentos.
    pub fn desde_args() -> Result<Config, String> {
        let mut config = Config {
            nodos: vec![
                "127.0.0.1:8001".to_string(),
                "127.0.0.1:8002".to_string(),
                "127.0.0.1:8003".to_string(),
            ],
            clientes: 10,
            pedidos: 100,
            comando: "EVENTOS".to_string(),
            corrida: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0)
                .to_string(),
        };
        let mut args = env::args().skip(1);
        while let Some(flag) = args.next() {
            let valor = args
                .next()
                .ok_or_else(|| format!("falta el valor de {flag}"))?;
            match flag.as_str() {
                "--nodos" => config.nodos = valor.split(',').map(str::to_string).collect(),
                "--clientes" => config.clientes = parsear(&flag, &valor)?,
                "--pedidos" => config.pedidos = parsear(&flag, &valor)?,
                "--comando" => config.comando = valor,
                _ => return Err(format!("opción desconocida: {flag}")),
            }
        }
        if config.nodos.is_empty() || config.clientes == 0 || config.pedidos == 0 {
            return Err("hace falta al menos un nodo, un cliente y un pedido".to_string());
        }
        Ok(config)
    }

    /// La línea del pedido número `pedido` del cliente `cliente`: el comando con un id de pedido
    /// propio donde dice `{id}`. Es la que se manda en todos los intentos de ese pedido, así un
    /// reintento lleva el mismo id y el cluster no lo hace dos veces.
    pub fn linea(&self, cliente: usize, pedido: usize) -> String {
        let id = format!("c{}-{cliente}-{pedido}", self.corrida);
        self.comando.replace("{id}", &id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Configuración de una corrida que manda ese comando.
    fn con_comando(comando: &str) -> Config {
        Config {
            nodos: vec!["127.0.0.1:8001".to_string()],
            clientes: 1,
            pedidos: 1,
            comando: comando.to_string(),
            corrida: "42".to_string(),
        }
    }

    #[test]
    fn cada_pedido_lleva_su_id_y_un_reintento_lo_repite() {
        let config = con_comando("RESERVAR {id} 1 2");
        assert_eq!(config.linea(3, 7), "RESERVAR c42-3-7 1 2");
        // la línea de un pedido es siempre la misma; la de otro pedido o de otro cliente, no
        assert_eq!(config.linea(3, 7), config.linea(3, 7));
        assert_ne!(config.linea(3, 7), config.linea(3, 8));
        assert_ne!(config.linea(3, 7), config.linea(4, 7));
        // un comando sin id va como está
        assert_eq!(con_comando("EVENTOS").linea(3, 7), "EVENTOS");
    }
}
