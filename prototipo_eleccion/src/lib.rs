//! Prototipo para comparar dos algoritmos de elección de líder, Bully y Ring, adaptados a un
//! cluster que replica un log. Cada algoritmo es una máquina de estados sin entrada ni salida:
//! recibe un evento y devuelve acciones. Un simulador con tiempo virtual hace de red y de reloj,
//! cuenta mensajes y tiempos, y verifica que la elección termine con un solo líder que tenga todo
//! lo confirmado.

pub mod accion;
pub mod alarma;
pub mod algoritmo;
pub mod azar;
pub mod escenario;
pub mod evento;
pub mod mensaje_anillo;
pub mod mensaje_bully;
pub mod nodo_anillo;
pub mod nodo_bully;
pub mod prioridad;
pub mod programado;
pub mod que;
pub mod resultado;
pub mod rol_anillo;
pub mod rol_bully;
pub mod simulador;
pub mod tiempos;
