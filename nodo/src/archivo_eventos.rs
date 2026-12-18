//! Lectura del catálogo de eventos desde un archivo de texto.
//! Una línea por evento: `id nombre zona zona ...`, con cada zona como `filasxasientos`.
//! El nombre no lleva espacios. Se ignoran las líneas vacías y las que empiezan con `#`.

use inventario::evento::Evento;
use inventario::zona::Zona;
use std::fs;

/// Lee el archivo y arma los eventos.
pub fn leer(ruta: &str) -> Result<Vec<Evento>, String> {
    let texto = fs::read_to_string(ruta).map_err(|e| format!("no se pudo leer {ruta}: {e}"))?;
    desde_texto(&texto)
}

/// Arma los eventos a partir del contenido del archivo.
pub fn desde_texto(texto: &str) -> Result<Vec<Evento>, String> {
    let eventos: Vec<Evento> = texto
        .lines()
        .map(str::trim)
        .filter(|linea| !linea.is_empty() && !linea.starts_with('#'))
        .map(evento_desde_linea)
        .collect::<Result<_, _>>()?;
    if eventos.is_empty() {
        return Err("el archivo de eventos no tiene eventos".to_string());
    }
    Ok(eventos)
}

/// Parsea una línea `id nombre zona...`.
fn evento_desde_linea(linea: &str) -> Result<Evento, String> {
    let partes: Vec<&str> = linea.split_whitespace().collect();
    let [id, nombre, zonas @ ..] = partes.as_slice() else {
        return Err(format!("línea de evento inválida: {linea}"));
    };
    if zonas.is_empty() {
        return Err(format!("el evento {id} no tiene zonas"));
    }
    let id = id
        .parse()
        .map_err(|_| format!("id de evento inválido: {id}"))?;
    let zonas = zonas
        .iter()
        .map(|z| zona_desde_texto(z))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Evento::nuevo(id, nombre, zonas))
}

/// Parsea una zona `filasxasientos`.
fn zona_desde_texto(texto: &str) -> Result<Zona, String> {
    let (filas, asientos) = texto
        .split_once('x')
        .ok_or_else(|| format!("zona inválida: {texto}"))?;
    let filas: u16 = filas
        .parse()
        .map_err(|_| format!("filas inválidas en zona {texto}"))?;
    let asientos: u16 = asientos
        .parse()
        .map_err(|_| format!("asientos inválidos en zona {texto}"))?;
    if filas == 0 || asientos == 0 {
        return Err(format!("la zona {texto} no tiene asientos"));
    }
    Ok(Zona::nueva(filas, asientos))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lee_eventos_con_sus_zonas() {
        let eventos = desde_texto("# catálogo\n1 River-Boca 2x3 1x4\n\n2 Final 1x10\n").unwrap();
        assert_eq!(eventos.len(), 2);
        assert_eq!(eventos[0].id(), 1);
        assert_eq!(eventos[0].nombre(), "River-Boca");
        assert_eq!(eventos[0].libres(), 10);
        assert_eq!(eventos[1].libres(), 10);
    }

    #[test]
    fn rechaza_lineas_incompletas_o_zonas_mal_escritas() {
        assert!(desde_texto("1 Solo-nombre\n").is_err());
        assert!(desde_texto("1 Evento 2-3\n").is_err());
        assert!(desde_texto("1 Evento 0x3\n").is_err());
        assert!(desde_texto("uno Evento 2x3\n").is_err());
        assert!(desde_texto("# nada\n").is_err());
    }
}
