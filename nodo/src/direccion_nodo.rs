//! Identidad y direcciones de un nodo según el archivo de configuración del cluster.

/// Identificador y direcciones de escucha de un nodo del cluster.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DireccionNodo {
    /// Identificador único del nodo dentro del cluster.
    pub id: u32,
    /// Dirección donde atiende a los demás nodos.
    pub nodos: String,
    /// Dirección donde atiende a los clientes.
    pub clientes: String,
}

impl DireccionNodo {
    /// Parsea una línea `id direccion_nodos direccion_clientes` del archivo de configuración.
    pub fn desde_linea(linea: &str) -> Result<DireccionNodo, String> {
        let partes: Vec<&str> = linea.split_whitespace().collect();
        let [id, nodos, clientes] = partes.as_slice() else {
            return Err(format!("línea de configuración inválida: {linea}"));
        };
        let id = id
            .parse()
            .map_err(|_| format!("id de nodo inválido: {id}"))?;
        Ok(DireccionNodo {
            id,
            nodos: nodos.to_string(),
            clientes: clientes.to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsea_una_linea_valida() {
        let direccion = DireccionNodo::desde_linea("2 127.0.0.1:7002 127.0.0.1:8002").unwrap();
        assert_eq!(direccion.id, 2);
        assert_eq!(direccion.nodos, "127.0.0.1:7002");
        assert_eq!(direccion.clientes, "127.0.0.1:8002");
    }

    #[test]
    fn rechaza_lineas_incompletas_o_con_id_invalido() {
        assert!(DireccionNodo::desde_linea("2 127.0.0.1:7002").is_err());
        assert!(DireccionNodo::desde_linea("dos 127.0.0.1:7002 127.0.0.1:8002").is_err());
    }
}
