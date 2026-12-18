//! Inventario con un candado por zona: zonas distintas no se esperan entre sí.
use crate::almacen_inventario::AlmacenInventario;
use crate::asiento_id::AsientoId;
use crate::error_inventario::ErrorInventario;
use crate::estado_asiento::EstadoAsiento;
use crate::reserva_id::ReservaId;
use crate::zona::Zona;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard};

/// Candados de varias zonas ya tomados, indexados por número de zona.
type ZonasBloqueadas<'a> = BTreeMap<usize, MutexGuard<'a, Vec<EstadoAsiento>>>;

/// Evento compartido entre hilos con un candado por zona.
///
/// Orden de candados (evita deadlocks): primero las zonas, de menor a mayor número,
/// y recién después el registro de reservas. Nunca se pide una zona teniendo tomado
/// el registro, ni una zona menor teniendo tomada una mayor.
///
/// Clonarlo no copia el evento: crea otro puntero a los mismos datos (`Arc`).
#[derive(Clone)]
pub struct InventarioPorZona {
    /// Forma de cada zona. No cambia nunca, por eso no necesita candado.
    zonas: Arc<Vec<Zona>>,
    /// Estado de los asientos de cada zona, cada una detrás de su propio candado.
    asientos: Arc<Vec<Mutex<Vec<EstadoAsiento>>>>,
    /// Asientos que retiene cada reserva activa, detrás de un candado propio.
    reservas: Arc<Mutex<HashMap<ReservaId, Vec<AsientoId>>>>,
}

impl InventarioPorZona {
    /// Crea un inventario con todos los asientos libres.
    pub fn nuevo(zonas: Vec<Zona>) -> Self {
        let asientos = zonas
            .iter()
            .map(|zona| Mutex::new(vec![EstadoAsiento::Libre; zona.capacidad()]))
            .collect();
        InventarioPorZona {
            zonas: Arc::new(zonas),
            asientos: Arc::new(asientos),
            reservas: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Lugar del asiento dentro de los asientos de su zona, o `None` si no existe.
    fn posicion(&self, asiento: AsientoId) -> Option<usize> {
        let zona = self.zonas.get(asiento.zona as usize)?;
        if asiento.fila >= zona.filas || asiento.numero >= zona.asientos_por_fila {
            return None;
        }
        Some(asiento.fila as usize * zona.asientos_por_fila as usize + asiento.numero as usize)
    }

    /// Toma el candado de una zona que se sabe existente.
    fn bloquear_zona(&self, zona: usize) -> MutexGuard<'_, Vec<EstadoAsiento>> {
        self.asientos[zona]
            .lock()
            .expect("el mutex de la zona quedó envenenado")
    }

    /// Toma el candado del registro de reservas.
    fn bloquear_reservas(&self) -> MutexGuard<'_, HashMap<ReservaId, Vec<AsientoId>>> {
        self.reservas
            .lock()
            .expect("el mutex de las reservas quedó envenenado")
    }

    /// Toma el candado de cada zona que tocan los asientos, siempre de menor a mayor.
    fn bloquear_zonas_de(&self, asientos: &[AsientoId]) -> ZonasBloqueadas<'_> {
        let numeros: BTreeSet<usize> = asientos.iter().map(|a| a.zona as usize).collect();
        numeros
            .into_iter()
            .map(|zona| (zona, self.bloquear_zona(zona)))
            .collect()
    }

    /// Retira la reserva del registro y devuelve sus asientos.
    fn retirar_reserva(&self, reserva: ReservaId) -> Result<Vec<AsientoId>, ErrorInventario> {
        self.bloquear_reservas()
            .remove(&reserva)
            .ok_or(ErrorInventario::ReservaInexistente(reserva))
    }

    /// Pone el mismo estado en todos los asientos dados, tomando sus zonas en orden.
    fn poner_estado(&self, asientos: &[AsientoId], estado: EstadoAsiento) {
        let mut zonas = self.bloquear_zonas_de(asientos);
        for &asiento in asientos {
            if let (Some(posicion), Some(estados)) = (
                self.posicion(asiento),
                zonas.get_mut(&(asiento.zona as usize)),
            ) {
                estados[posicion] = estado;
            }
        }
    }

    /// Busca `cantidad` asientos libres consecutivos en una fila de una zona.
    fn buscar_juntos_en(
        &self,
        numero: usize,
        zona: &Zona,
        cantidad: usize,
    ) -> Option<Vec<AsientoId>> {
        let estados = self.bloquear_zona(numero);
        for fila in 0..zona.filas {
            let mut racha = Vec::new();
            for asiento in 0..zona.asientos_por_fila {
                let posicion = fila as usize * zona.asientos_por_fila as usize + asiento as usize;
                if estados[posicion].esta_libre() {
                    racha.push(AsientoId::nuevo(numero as u16, fila, asiento));
                    if racha.len() == cantidad {
                        return Some(racha);
                    }
                } else {
                    racha.clear();
                }
            }
        }
        None
    }

    /// Los primeros `cantidad` asientos libres, zona por zona. `None` si no alcanzan.
    fn primeros_libres(&self, cantidad: usize) -> Option<Vec<AsientoId>> {
        let mut elegidos = Vec::with_capacity(cantidad);
        for (numero, zona) in self.zonas.iter().enumerate() {
            let estados = self.bloquear_zona(numero);
            for (posicion, estado) in estados.iter().enumerate() {
                if estado.esta_libre() {
                    let ancho = zona.asientos_por_fila as usize;
                    elegidos.push(AsientoId::nuevo(
                        numero as u16,
                        (posicion / ancho) as u16,
                        (posicion % ancho) as u16,
                    ));
                    if elegidos.len() == cantidad {
                        return Some(elegidos);
                    }
                }
            }
        }
        None
    }
}

impl AlmacenInventario for InventarioPorZona {
    /// Mira una zona por vez, así que es una sugerencia: cuando se reserve puede haber cambiado.
    fn sugerir(&self, cantidad: usize) -> Option<Vec<AsientoId>> {
        if cantidad == 0 {
            return None;
        }
        self.zonas
            .iter()
            .enumerate()
            .find_map(|(numero, zona)| self.buscar_juntos_en(numero, zona, cantidad))
            .or_else(|| self.primeros_libres(cantidad))
    }

    fn reservar(&self, reserva: ReservaId, asientos: &[AsientoId]) -> Result<(), ErrorInventario> {
        if asientos.is_empty() {
            return Err(ErrorInventario::SinAsientos);
        }
        let mut vistos = HashSet::new();
        let mut posiciones = Vec::with_capacity(asientos.len());
        for &asiento in asientos {
            if !vistos.insert(asiento) {
                return Err(ErrorInventario::AsientoRepetido(asiento));
            }
            let posicion = self
                .posicion(asiento)
                .ok_or(ErrorInventario::AsientoInexistente(asiento))?;
            posiciones.push(posicion);
        }
        let mut zonas = self.bloquear_zonas_de(asientos);
        let mut reservas = self.bloquear_reservas();
        if reservas.contains_key(&reserva) {
            return Err(ErrorInventario::ReservaYaExiste(reserva));
        }
        for (&asiento, &posicion) in asientos.iter().zip(&posiciones) {
            if !zonas[&(asiento.zona as usize)][posicion].esta_libre() {
                return Err(ErrorInventario::AsientoOcupado(asiento));
            }
        }
        for (&asiento, &posicion) in asientos.iter().zip(&posiciones) {
            if let Some(estados) = zonas.get_mut(&(asiento.zona as usize)) {
                estados[posicion] = EstadoAsiento::Reservado(reserva);
            }
        }
        reservas.insert(reserva, asientos.to_vec());
        Ok(())
    }

    fn confirmar(&self, reserva: ReservaId) -> Result<Vec<AsientoId>, ErrorInventario> {
        let asientos = self.retirar_reserva(reserva)?;
        self.poner_estado(&asientos, EstadoAsiento::Vendido);
        Ok(asientos)
    }

    fn liberar(&self, reserva: ReservaId) -> Result<Vec<AsientoId>, ErrorInventario> {
        let asientos = self.retirar_reserva(reserva)?;
        self.poner_estado(&asientos, EstadoAsiento::Libre);
        Ok(asientos)
    }

    /// Cuenta zona por zona, sin congelar el resto: puede ser un valor apenas viejo.
    fn libres(&self) -> usize {
        (0..self.zonas.len())
            .map(|zona| {
                self.bloquear_zona(zona)
                    .iter()
                    .filter(|estado| estado.esta_libre())
                    .count()
            })
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Inventario de prueba: una zona de 2 filas de 3 asientos y otra de 1 fila de 4.
    fn inventario_de_prueba() -> InventarioPorZona {
        InventarioPorZona::nuevo(vec![Zona::nueva(2, 3), Zona::nueva(1, 4)])
    }

    /// Atajo para armar el identificador de un asiento.
    fn a(zona: u16, fila: u16, numero: u16) -> AsientoId {
        AsientoId::nuevo(zona, fila, numero)
    }

    #[test]
    fn empieza_con_todos_los_asientos_libres() {
        assert_eq!(inventario_de_prueba().libres(), 10);
    }

    #[test]
    fn reservar_en_dos_zonas_a_la_vez_deja_todo_reservado() {
        let inventario = inventario_de_prueba();
        let pedido = [a(1, 0, 0), a(0, 0, 0)];
        assert_eq!(inventario.reservar(ReservaId(1), &pedido), Ok(()));
        assert_eq!(inventario.libres(), 8);
    }

    #[test]
    fn si_un_asiento_esta_ocupado_no_se_toca_ninguna_zona() {
        let inventario = inventario_de_prueba();
        inventario.reservar(ReservaId(1), &[a(1, 0, 1)]).unwrap();
        let resultado = inventario.reservar(ReservaId(2), &[a(0, 0, 0), a(1, 0, 1)]);
        assert_eq!(resultado, Err(ErrorInventario::AsientoOcupado(a(1, 0, 1))));
        assert_eq!(inventario.libres(), 9);
    }

    #[test]
    fn rechaza_pedidos_invalidos_sin_tocar_nada() {
        let inventario = inventario_de_prueba();
        assert_eq!(
            inventario.reservar(ReservaId(1), &[]),
            Err(ErrorInventario::SinAsientos)
        );
        assert_eq!(
            inventario.reservar(ReservaId(1), &[a(0, 0, 0), a(0, 0, 0)]),
            Err(ErrorInventario::AsientoRepetido(a(0, 0, 0)))
        );
        assert_eq!(
            inventario.reservar(ReservaId(1), &[a(2, 0, 0)]),
            Err(ErrorInventario::AsientoInexistente(a(2, 0, 0)))
        );
        assert_eq!(inventario.libres(), 10);
    }

    #[test]
    fn no_se_puede_reutilizar_el_id_de_una_reserva() {
        let inventario = inventario_de_prueba();
        inventario.reservar(ReservaId(1), &[a(0, 0, 0)]).unwrap();
        assert_eq!(
            inventario.reservar(ReservaId(1), &[a(0, 0, 1)]),
            Err(ErrorInventario::ReservaYaExiste(ReservaId(1)))
        );
    }

    #[test]
    fn confirmar_y_liberar_actuan_sobre_todas_las_zonas_de_la_reserva() {
        let inventario = inventario_de_prueba();
        let pedido = [a(0, 1, 2), a(1, 0, 3)];
        inventario.reservar(ReservaId(1), &pedido).unwrap();
        assert_eq!(inventario.confirmar(ReservaId(1)), Ok(pedido.to_vec()));
        assert_eq!(inventario.libres(), 8);
        inventario
            .reservar(ReservaId(2), &[a(0, 0, 0), a(1, 0, 0)])
            .unwrap();
        assert_eq!(
            inventario.liberar(ReservaId(2)),
            Ok(vec![a(0, 0, 0), a(1, 0, 0)])
        );
        assert_eq!(inventario.libres(), 8);
    }

    #[test]
    fn confirmar_o_liberar_una_reserva_desconocida_falla() {
        let inventario = inventario_de_prueba();
        let desconocida = ErrorInventario::ReservaInexistente(ReservaId(9));
        assert_eq!(inventario.confirmar(ReservaId(9)), Err(desconocida));
        assert_eq!(inventario.liberar(ReservaId(9)), Err(desconocida));
    }

    #[test]
    fn sugiere_asientos_juntos_y_salta_los_ocupados() {
        let inventario = inventario_de_prueba();
        assert_eq!(inventario.sugerir(2), Some(vec![a(0, 0, 0), a(0, 0, 1)]));
        inventario.reservar(ReservaId(1), &[a(0, 0, 1)]).unwrap();
        assert_eq!(inventario.sugerir(2), Some(vec![a(0, 1, 0), a(0, 1, 1)]));
    }

    #[test]
    fn si_no_hay_tramo_continuo_sugiere_los_primeros_libres() {
        let inventario = inventario_de_prueba();
        inventario.reservar(ReservaId(1), &[a(1, 0, 1)]).unwrap();
        assert_eq!(
            inventario.sugerir(4),
            Some(vec![a(0, 0, 0), a(0, 0, 1), a(0, 0, 2), a(0, 1, 0)])
        );
    }

    #[test]
    fn no_sugiere_si_no_alcanzan_los_asientos_o_se_piden_cero() {
        let inventario = inventario_de_prueba();
        assert_eq!(inventario.sugerir(11), None);
        assert_eq!(inventario.sugerir(0), None);
    }

    #[test]
    fn se_puede_usar_como_objeto_de_trait() {
        let almacen: Box<dyn AlmacenInventario> = Box::new(inventario_de_prueba());
        assert_eq!(almacen.libres(), 10);
    }
}
