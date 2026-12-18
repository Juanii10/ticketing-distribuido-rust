//!Evento deportivo con el estado de sus asientos
use crate::asiento_id::AsientoId;
use crate::error_inventario::ErrorInventario;
use crate::estado_asiento::EstadoAsiento;
use crate::reserva_id::ReservaId;
use crate::zona::Zona;
use std::collections::{HashMap, HashSet};

///Evento con sus zonas y el estado de cada asiento
pub struct Evento {
    ///Identificador del evento
    id: u32,
    ///Nombre para mostrar
    nombre: String,
    ///Zonas del estadio, en el orden en que se numeran
    zonas: Vec<Zona>,
    ///Estado de todos los asientos, zona por zona y fila por fila
    asientos: Vec<EstadoAsiento>,
    ///Asientos que retiene cada reserva activa
    reservas: HashMap<ReservaId, Vec<AsientoId>>,
}

impl Evento {
    ///Crea un evento con todos los asientos libres
    pub fn nuevo(id: u32, nombre: &str, zonas: Vec<Zona>) -> Self {
        let total: usize = zonas.iter().map(Zona::capacidad).sum();
        Evento {
            id,
            nombre: nombre.to_string(),
            zonas,
            asientos: vec![EstadoAsiento::Libre; total],
            reservas: HashMap::new(),
        }
    }

    ///Identificador del evento
    pub fn id(&self) -> u32 {
        self.id
    }

    ///Nombre del evento
    pub fn nombre(&self) -> &str {
        &self.nombre
    }

    ///Posicion del asiento dentro de `asientos`, o `None` si el asiento no existe
    fn indice(&self, asiento: AsientoId) -> Option<usize> {
        let zona = self.zonas.get(asiento.zona as usize)?;
        if asiento.fila >= zona.filas || asiento.numero >= zona.asientos_por_fila {
            return None;
        }
        let anteriores: usize = self.zonas[..asiento.zona as usize]
            .iter()
            .map(Zona::capacidad)
            .sum();
        let en_la_zona =
            asiento.fila as usize * zona.asientos_por_fila as usize + asiento.numero as usize;
        Some(anteriores + en_la_zona)
    }

    ///Estado del asiento, o `None` si el asiento no existe en este evento
    pub fn estado(&self, asiento: AsientoId) -> Option<EstadoAsiento> {
        self.indice(asiento).map(|i| self.asientos[i])
    }

    ///Cantidad de asientos libres
    pub fn libres(&self) -> usize {
        self.asientos.iter().filter(|a| a.esta_libre()).count()
    }

    ///Asientos libres, en el orden en que se numeran
    pub fn asientos_libres(&self) -> Vec<AsientoId> {
        self.ids_en_orden()
            .filter(|&asiento| self.estado(asiento) == Some(EstadoAsiento::Libre))
            .collect()
    }

    ///Iterador que genera todos los asientos del evento en orden
    fn ids_en_orden(&self) -> impl Iterator<Item = AsientoId> + '_ {
        self.zonas.iter().enumerate().flat_map(|(zona_id, zona)| {
            (0..zona.filas).flat_map(move |fila| {
                (0..zona.asientos_por_fila)
                    .map(move |numero| AsientoId::nuevo(zona_id as u16, fila, numero))
            })
        })
    }

    ///Sugiere "cantidad" de asientos libres, juntos en una misma fila si existen, si no, los primeros libres en orden y "None" si no alcanzan
    pub fn sugerir(&self, cantidad: usize) -> Option<Vec<AsientoId>> {
        if cantidad == 0 || cantidad > self.libres() {
            return None;
        }
        self.buscar_juntos(cantidad)
            .or_else(|| Some(self.primeros_libres(cantidad)))
    }

    ///Busca "cantidad" de asientos libres consecutivos dentro de una misma fila
    fn buscar_juntos(&self, cantidad: usize) -> Option<Vec<AsientoId>> {
        let mut racha: Vec<AsientoId> = Vec::new();
        for asiento in self.ids_en_orden() {
            let libre = self.estado(asiento) == Some(EstadoAsiento::Libre);
            let sigue_la_fila = racha
                .last()
                .is_some_and(|ultimo| ultimo.zona == asiento.zona && ultimo.fila == asiento.fila);
            if !(libre && sigue_la_fila) {
                racha.clear();
            }
            if libre {
                racha.push(asiento);
                if racha.len() == cantidad {
                    return Some(racha);
                }
            }
        }
        None
    }

    ///Los primeros "cantidad" de asientos libres, en orden
    fn primeros_libres(&self, cantidad: usize) -> Vec<AsientoId> {
        self.ids_en_orden()
            .filter(|&asiento| self.estado(asiento) == Some(EstadoAsiento::Libre))
            .take(cantidad)
            .collect()
    }

    ///Reserva todos los asientos pedidos o ninguno
    pub fn reservar(
        &mut self,
        reserva: ReservaId,
        asientos: &[AsientoId],
    ) -> Result<(), ErrorInventario> {
        if asientos.is_empty() {
            return Err(ErrorInventario::SinAsientos);
        }
        if self.reservas.contains_key(&reserva) {
            return Err(ErrorInventario::ReservaYaExiste(reserva));
        }
        let mut vistos = HashSet::new();
        let mut posiciones = Vec::with_capacity(asientos.len());
        for &asiento in asientos {
            if !vistos.insert(asiento) {
                return Err(ErrorInventario::AsientoRepetido(asiento));
            }
            let posicion = self
                .indice(asiento)
                .ok_or(ErrorInventario::AsientoInexistente(asiento))?;
            if !self.asientos[posicion].esta_libre() {
                return Err(ErrorInventario::AsientoOcupado(asiento));
            }
            posiciones.push(posicion);
        }
        for posicion in posiciones {
            self.asientos[posicion] = EstadoAsiento::Reservado(reserva);
        }
        self.reservas.insert(reserva, asientos.to_vec());
        Ok(())
    }

    ///Confirma la compra: los asientos de la reserva pasan a vendidos
    pub fn confirmar(&mut self, reserva: ReservaId) -> Result<Vec<AsientoId>, ErrorInventario> {
        let asientos = self
            .reservas
            .remove(&reserva)
            .ok_or(ErrorInventario::ReservaInexistente(reserva))?;
        for &asiento in &asientos {
            self.poner_estado(asiento, EstadoAsiento::Vendido);
        }
        Ok(asientos)
    }

    ///Cancela la reserva: los asientos de la reserva vuelven a libres
    pub fn liberar(&mut self, reserva: ReservaId) -> Result<Vec<AsientoId>, ErrorInventario> {
        let asientos = self
            .reservas
            .remove(&reserva)
            .ok_or(ErrorInventario::ReservaInexistente(reserva))?;
        for &asiento in &asientos {
            self.poner_estado(asiento, EstadoAsiento::Libre);
        }
        Ok(asientos)
    }

    ///Cambia el estado de un asiento que se sabe existente
    fn poner_estado(&mut self, asiento: AsientoId, estado: EstadoAsiento) {
        if let Some(posicion) = self.indice(asiento) {
            self.asientos[posicion] = estado;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    ///Evento de prueba: una zona de 2 filas de 3 asientos y otra de 1 fila de 4
    fn evento_de_prueba() -> Evento {
        Evento::nuevo(
            7,
            "River - Boca",
            vec![Zona::nueva(2, 3), Zona::nueva(1, 4)],
        )
    }

    #[test]
    fn empieza_con_todos_los_asientos_libres() {
        assert_eq!(evento_de_prueba().libres(), 10);
    }

    #[test]
    fn conoce_su_id_y_su_nombre() {
        let evento = evento_de_prueba();
        assert_eq!(evento.id(), 7);
        assert_eq!(evento.nombre(), "River - Boca");
    }

    #[test]
    fn un_asiento_existente_esta_libre() {
        let estado = evento_de_prueba().estado(AsientoId::nuevo(1, 0, 3));
        assert_eq!(estado, Some(EstadoAsiento::Libre));
    }

    #[test]
    fn un_asiento_inexistente_no_tiene_estado() {
        let evento = evento_de_prueba();
        assert_eq!(evento.estado(AsientoId::nuevo(1, 0, 4)), None);
        assert_eq!(evento.estado(AsientoId::nuevo(0, 2, 0)), None);
        assert_eq!(evento.estado(AsientoId::nuevo(2, 0, 0)), None);
    }

    #[test]
    fn cada_asiento_tiene_su_propio_indice() {
        let evento = evento_de_prueba();
        assert_eq!(evento.indice(AsientoId::nuevo(0, 0, 0)), Some(0));
        assert_eq!(evento.indice(AsientoId::nuevo(0, 1, 2)), Some(5));
        assert_eq!(evento.indice(AsientoId::nuevo(1, 0, 0)), Some(6));
        assert_eq!(evento.indice(AsientoId::nuevo(1, 0, 3)), Some(9));
    }

    ///Atajo para armar el identificador de un asiento de la zona 0
    fn a(fila: u16, numero: u16) -> AsientoId {
        AsientoId::nuevo(0, fila, numero)
    }

    #[test]
    fn reservar_deja_los_asientos_reservados() {
        let mut evento = evento_de_prueba();
        assert_eq!(evento.reservar(ReservaId(1), &[a(0, 0), a(0, 1)]), Ok(()));
        assert_eq!(evento.libres(), 8);
        assert_eq!(
            evento.estado(a(0, 0)),
            Some(EstadoAsiento::Reservado(ReservaId(1)))
        );
    }

    #[test]
    fn reservar_un_asiento_ocupado_falla_y_no_toca_nada() {
        let mut evento = evento_de_prueba();
        evento.reservar(ReservaId(1), &[a(0, 1)]).unwrap();
        let resultado = evento.reservar(ReservaId(2), &[a(0, 0), a(0, 1)]);
        assert_eq!(resultado, Err(ErrorInventario::AsientoOcupado(a(0, 1))));
        assert_eq!(evento.estado(a(0, 0)), Some(EstadoAsiento::Libre));
        assert_eq!(evento.libres(), 9);
    }

    #[test]
    fn reservar_rechaza_asientos_inexistentes_repetidos_o_ninguno() {
        let mut evento = evento_de_prueba();
        let fuera = a(5, 0);
        assert_eq!(
            evento.reservar(ReservaId(1), &[a(0, 0), fuera]),
            Err(ErrorInventario::AsientoInexistente(fuera))
        );
        assert_eq!(
            evento.reservar(ReservaId(1), &[a(0, 0), a(0, 0)]),
            Err(ErrorInventario::AsientoRepetido(a(0, 0)))
        );
        assert_eq!(
            evento.reservar(ReservaId(1), &[]),
            Err(ErrorInventario::SinAsientos)
        );
        assert_eq!(evento.libres(), 10);
    }

    #[test]
    fn no_se_puede_reutilizar_el_id_de_una_reserva() {
        let mut evento = evento_de_prueba();
        evento.reservar(ReservaId(1), &[a(0, 0)]).unwrap();
        assert_eq!(
            evento.reservar(ReservaId(1), &[a(0, 1)]),
            Err(ErrorInventario::ReservaYaExiste(ReservaId(1)))
        );
    }

    #[test]
    fn confirmar_vende_los_asientos_y_no_se_pueden_volver_a_reservar() {
        let mut evento = evento_de_prueba();
        evento.reservar(ReservaId(1), &[a(0, 0)]).unwrap();
        assert_eq!(evento.confirmar(ReservaId(1)), Ok(vec![a(0, 0)]));
        assert_eq!(evento.estado(a(0, 0)), Some(EstadoAsiento::Vendido));
        assert_eq!(
            evento.reservar(ReservaId(2), &[a(0, 0)]),
            Err(ErrorInventario::AsientoOcupado(a(0, 0)))
        );
    }

    #[test]
    fn liberar_devuelve_los_asientos_a_libres() {
        let mut evento = evento_de_prueba();
        evento.reservar(ReservaId(1), &[a(0, 0), a(0, 1)]).unwrap();
        assert_eq!(evento.liberar(ReservaId(1)), Ok(vec![a(0, 0), a(0, 1)]));
        assert_eq!(evento.libres(), 10);
    }

    #[test]
    fn confirmar_o_liberar_una_reserva_desconocida_falla() {
        let mut evento = evento_de_prueba();
        let desconocida = ErrorInventario::ReservaInexistente(ReservaId(9));
        assert_eq!(evento.confirmar(ReservaId(9)), Err(desconocida));
        assert_eq!(evento.liberar(ReservaId(9)), Err(desconocida));
    }

    #[test]
    fn lista_los_asientos_libres_en_orden_sin_los_ocupados() {
        let mut evento = evento_de_prueba();
        evento.reservar(ReservaId(1), &[a(0, 1), a(1, 0)]).unwrap();
        let libres = evento.asientos_libres();
        assert_eq!(libres.len(), 8);
        assert_eq!(libres[0], a(0, 0));
        assert_eq!(libres[1], a(0, 2));
        assert!(!libres.contains(&a(0, 1)));
    }

    #[test]
    fn sugiere_asientos_juntos_en_la_misma_fila() {
        let evento = evento_de_prueba();
        assert_eq!(evento.sugerir(2), Some(vec![a(0, 0), a(0, 1)]));
    }

    #[test]
    fn salta_los_ocupados_para_encontrar_un_tramo_continuo() {
        let mut evento = evento_de_prueba();
        evento.reservar(ReservaId(1), &[a(0, 1)]).unwrap();
        assert_eq!(evento.sugerir(2), Some(vec![a(1, 0), a(1, 1)]));
    }

    #[test]
    fn solo_una_fila_larga_alcanza_para_cuatro_juntos() {
        let evento = evento_de_prueba();
        let esperado = (0..4).map(|n| AsientoId::nuevo(1, 0, n)).collect();
        assert_eq!(evento.sugerir(4), Some(esperado));
    }

    #[test]
    fn si_no_hay_tramo_continuo_sugiere_los_primeros_libres() {
        let mut evento = evento_de_prueba();
        evento
            .reservar(ReservaId(1), &[AsientoId::nuevo(1, 0, 1)])
            .unwrap();
        assert_eq!(
            evento.sugerir(4),
            Some(vec![a(0, 0), a(0, 1), a(0, 2), a(1, 0)])
        );
    }

    #[test]
    fn no_sugiere_si_no_alcanzan_los_asientos_o_se_piden_cero() {
        let evento = evento_de_prueba();
        assert_eq!(evento.sugerir(11), None);
        assert_eq!(evento.sugerir(0), None);
    }
}
