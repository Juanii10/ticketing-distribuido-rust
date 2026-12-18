//! Tests del protocolo del cluster sobre un cluster simulado: varios nodos en un mismo proceso,
//! con el tiempo, la red y el disco en manos del test.
//!
//! Lo que se prueba es la máquina de estados de cada nodo, la misma que corre el proceso. Como
//! no tiene red ni reloj propios, acá los mensajes llegan cuando el test lo decide: se puede
//! matar a un nodo entre dos mensajes, cortar un enlace o detener un proceso, y repetir la
//! corrida igual todas las veces. Después de cada evento el cluster simulado controla las
//! propiedades que el protocolo tiene que cumplir siempre.

mod ayudas;
mod azar;
mod cluster_simulado;
mod en_vuelo;
mod nodo_simulado;

mod caos;
mod compras;
mod eleccion;
mod liderazgo;
mod reintentos;
mod vencimientos;
