//! Los casos que se simulan.

use crate::azar::Azar;

/// Ventana, en microsegundos, en la que los nodos notan la caída del coordinador: un período de
/// latido, porque cada uno recibió el último latido en un momento distinto.
pub const VENTANA_DETECCION: u64 = 300_000;

/// Un caso a simular: un cluster cuyo coordinador acaba de caerse.
#[derive(Clone, Debug)]
pub struct Escenario {
    /// Cantidad de nodos; los ids van de 1 a `n`.
    pub n: usize,
    /// Coordinador que se cayó.
    pub lider_caido: u32,
    /// Época en la que estaba el cluster.
    pub epoca: u64,
    /// Última entrada del log de cada nodo, como (época, secuencia). La posición `i` es el nodo
    /// `i + 1`.
    pub logs: Vec<(u64, u64)>,
    /// Instante en que cada nodo nota la caída. `None` si no la nota por su cuenta.
    pub deteccion: Vec<Option<u64>>,
    /// Otros nodos que se caen, con el instante. En el instante cero ya arrancan caídos.
    pub muertes: Vec<(u32, u64)>,
    /// Si quien le manda a un nodo caído se entera enseguida (conexión rechazada) o recién
    /// cuando vence la espera.
    pub falla_visible: bool,
    /// Última entrada confirmada, como (época, secuencia): el coordinador nuevo tiene que tenerla.
    pub confirmado: (u64, u64),
}

impl Escenario {
    /// Base común: se cae el coordinador, que es el nodo de mayor id, y todos los demás tienen el
    /// log completo. El nodo `primero` nota la caída en el instante cero y los demás dentro de
    /// `ventana`.
    fn base(n: usize, primero: u32, ventana: u64, azar: &mut Azar) -> Escenario {
        let lider_caido = n as u32;
        let epoca = n as u64;
        let deteccion = (1..=n as u32)
            .map(|id| {
                if id == lider_caido {
                    None
                } else if id == primero {
                    Some(0)
                } else {
                    Some(azar.entre(0, ventana))
                }
            })
            .collect();
        Escenario {
            n,
            lider_caido,
            epoca,
            logs: vec![(epoca, 100); n],
            deteccion,
            muertes: Vec::new(),
            falla_visible: false,
            confirmado: (epoca, 100),
        }
    }

    /// Un nodo vivo al azar.
    fn alguno(n: usize, azar: &mut Azar) -> u32 {
        azar.entre(1, n as u64 - 1) as u32
    }

    /// Se cae el coordinador y los demás, todos con el log completo, lo notan en momentos
    /// distintos dentro de un período de latido.
    pub fn deteccion_escalonada(n: usize, azar: &mut Azar) -> Escenario {
        let primero = Escenario::alguno(n, azar);
        Escenario::base(n, primero, VENTANA_DETECCION, azar)
    }

    /// Se cae el coordinador y todos los demás lo notan en el mismo instante.
    pub fn deteccion_simultanea(n: usize, azar: &mut Azar) -> Escenario {
        let primero = Escenario::alguno(n, azar);
        Escenario::base(n, primero, 0, azar)
    }

    /// Cada nodo vivo tiene el log un poco más largo que otro, y el único que nota la caída a
    /// tiempo es el de log más corto. Es el peor caso de Bully: todos los demás le ganan.
    pub fn arranca_el_mas_atrasado(n: usize, azar: &mut Azar) -> Escenario {
        let vivos = n - 1;
        let mut orden: Vec<usize> = (0..vivos).collect();
        for i in (1..vivos).rev() {
            orden.swap(i, azar.entre(0, i as u64) as usize);
        }
        let primero = orden[0] as u32 + 1;
        let mut escenario = Escenario::base(n, primero, 0, azar);
        for (rango, nodo) in orden.iter().enumerate() {
            escenario.logs[*nodo] = (escenario.epoca, 100 + rango as u64);
            if rango > 0 {
                escenario.deteccion[*nodo] = Some(VENTANA_DETECCION);
            }
        }
        escenario
    }

    /// Además del coordinador hay `cuantos` nodos caídos desde antes.
    pub fn caidos_de_mas(
        n: usize,
        cuantos: usize,
        falla_visible: bool,
        azar: &mut Azar,
    ) -> Escenario {
        let mut candidatos: Vec<u32> = (1..n as u32).collect();
        let mut caidos = Vec::new();
        for _ in 0..cuantos.min(candidatos.len().saturating_sub(1)) {
            let i = azar.entre(0, candidatos.len() as u64 - 1) as usize;
            caidos.push(candidatos.swap_remove(i));
        }
        let primero = candidatos[azar.entre(0, candidatos.len() as u64 - 1) as usize];
        let mut escenario = Escenario::base(n, primero, VENTANA_DETECCION, azar);
        escenario.muertes = caidos.into_iter().map(|id| (id, 0)).collect();
        escenario.falla_visible = falla_visible;
        escenario
    }

    /// Un nodo más se cae mientras la elección está en curso.
    pub fn cae_uno_en_el_medio(n: usize, azar: &mut Azar) -> Escenario {
        let primero = Escenario::alguno(n, azar);
        let mut escenario = Escenario::base(n, primero, VENTANA_DETECCION, azar);
        let cae = Escenario::alguno(n, azar);
        let cuando = azar.entre(1, 2 * n as u64 * 1_500);
        escenario.muertes = vec![(cae, cuando)];
        escenario
    }
}
