//!Sector del estadio con sus filas de asientos

///Zona rectangular del estadio (todas las filas tienen la misma cantidad de asientos)
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Zona {
    ///Cantidad de filas de la zona
    pub filas: u16,
    ///Cantidad de asientos por fila
    pub asientos_por_fila: u16,
}

impl Zona {
    ///Crea una zona con la cantidad de filas y de asientos por fila indicada
    pub fn nueva(filas: u16, asientos_por_fila: u16) -> Self {
        Zona {
            filas,
            asientos_por_fila,
        }
    }

    ///Cantidad total de asientos de la zona
    pub fn capacidad(&self) -> usize {
        self.filas as usize * self.asientos_por_fila as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_capacidad_es_filas_por_asientos() {
        assert_eq!(Zona::nueva(4, 25).capacidad(), 100);
    }
}
