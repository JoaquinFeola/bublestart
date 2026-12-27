//! La fila de instalación: una app por vez, con parada entre apps y reintento de las que fallan.

use crate::winget::Fin;

#[derive(Debug, Clone, PartialEq)]
pub enum Estado {
    Espera,
    EnCurso,
    Terminada(Fin),
    Web,
    Salteada,
}

pub struct Turno {
    pub app: usize,
    pub estado: Estado,
}

#[derive(Default)]
pub struct Cola {
    pub turnos: Vec<Turno>,
}

impl Cola {
    pub fn nueva(apps: Vec<usize>) -> Self {
        Self { turnos: apps.into_iter().map(|app| Turno { app, estado: Estado::Espera }).collect() }
    }

    pub fn en_curso(&self) -> Option<usize> {
        self.turnos.iter().position(|t| t.estado == Estado::EnCurso)
    }

    /// Pone en curso el próximo turno. `None` si ya hay uno o no queda ninguno.
    pub fn avanzar(&mut self) -> Option<usize> {
        if self.en_curso().is_some() {
            return None;
        }
        let i = self.turnos.iter().position(|t| t.estado == Estado::Espera)?;
        self.turnos[i].estado = Estado::EnCurso;
        Some(i)
    }

    /// Saltea lo que falta. La app en curso termina: cortarla a la mitad la dejaría rota.
    pub fn parar(&mut self) {
        for t in &mut self.turnos {
            if t.estado == Estado::Espera {
                t.estado = Estado::Salteada;
            }
        }
    }

    pub fn reintentar(&mut self) {
        for t in &mut self.turnos {
            if matches!(t.estado, Estado::Salteada | Estado::Terminada(Fin::Fallo(_))) {
                t.estado = Estado::Espera;
            }
        }
    }

    pub fn terminados(&self) -> usize {
        self.turnos.iter().filter(|t| !matches!(t.estado, Estado::Espera | Estado::EnCurso)).count()
    }

    pub fn pendientes_de_reintento(&self) -> usize {
        let falta = |t: &&Turno| matches!(t.estado, Estado::Salteada | Estado::Terminada(Fin::Fallo(_)));
        self.turnos.iter().filter(falta).count()
    }

    pub fn quedan(&self) -> bool {
        self.turnos.iter().any(|t| matches!(t.estado, Estado::Espera | Estado::EnCurso))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn va_de_a_una() {
        let mut c = Cola::nueva(vec![7, 9]);
        assert_eq!(c.avanzar(), Some(0));
        assert_eq!(c.avanzar(), None);
        c.turnos[0].estado = Estado::Terminada(Fin::Lista);
        assert_eq!(c.avanzar(), Some(1));
        c.turnos[1].estado = Estado::Terminada(Fin::YaEstaba);
        assert!(!c.quedan());
        assert_eq!(c.terminados(), 2);
    }

    #[test]
    fn parar_deja_terminar_la_actual_y_se_puede_reintentar() {
        let mut c = Cola::nueva(vec![1, 2, 3]);
        c.avanzar();
        c.parar();
        assert_eq!(c.en_curso(), Some(0));
        c.turnos[0].estado = Estado::Terminada(Fin::Fallo("x".into()));
        assert_eq!(c.avanzar(), None);
        assert_eq!(c.pendientes_de_reintento(), 3);
        c.reintentar();
        assert_eq!(c.avanzar(), Some(0));
    }
}
