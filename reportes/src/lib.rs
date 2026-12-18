//! Reportes batch de ventas: la misma cuenta calculada de dos maneras, desde un hilo
//! dentro del nodo o desde un proceso aparte que lee el log en disco; y los reportes
//! impositivos de la versión final: el diario de ventas concretadas y el mensual de pagos.

pub mod agregador;
mod en_curso;
pub mod estado_pago;
pub mod fecha;
pub mod mes;
mod pago_en_log;
pub mod reporte;
pub mod reporte_desde_archivo;
pub mod reporte_diario;
pub mod reporte_en_hilo;
pub mod reporte_pagos;
mod reserva_en_log;
pub mod total_pagos;
pub mod venta_concretada;
