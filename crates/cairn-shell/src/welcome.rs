//! Asistente de bienvenida (`docs/design/visual-contract.md`).

use cairn_theme::motion::MotionSpec;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WelcomeStep {
    Bienvenida,
    IdiomaRegion,
    Apariencia,
    Usuario,
    Wifi,
    Aplicaciones,
    Privacidad,
    Finalizacion,
}

impl WelcomeStep {
    pub const ALL: [Self; 8] = [
        Self::Bienvenida,
        Self::IdiomaRegion,
        Self::Apariencia,
        Self::Usuario,
        Self::Wifi,
        Self::Aplicaciones,
        Self::Privacidad,
        Self::Finalizacion,
    ];
}

#[derive(Debug, Clone)]
pub struct WelcomeWizard {
    pub index: usize,
    pub completed: bool,
    pub transition_progress: f32,
}

impl Default for WelcomeWizard {
    fn default() -> Self {
        Self {
            index: 0,
            completed: false,
            transition_progress: 1.0,
        }
    }
}

impl WelcomeWizard {
    pub fn current(&self) -> WelcomeStep {
        WelcomeStep::ALL[self.index]
    }

    pub fn next(&mut self, reduced_motion: bool) {
        if self.index + 1 < WelcomeStep::ALL.len() {
            self.index += 1;
            self.transition_progress = if reduced_motion { 1.0 } else { 0.0 };
        } else {
            self.completed = true;
        }
    }

    pub fn prev(&mut self, reduced_motion: bool) {
        if self.index > 0 {
            self.index -= 1;
            self.transition_progress = if reduced_motion { 1.0 } else { 0.0 };
        }
    }

    pub fn tick(&mut self, dt_ms: u32, reduced_motion: bool) {
        if self.transition_progress < 1.0 {
            if reduced_motion {
                self.transition_progress = 1.0;
            } else {
                let dur = MotionSpec::WIZARD_STEP.duration_ms as f32;
                self.transition_progress = (self.transition_progress + dt_ms as f32 / dur).min(1.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walks_all_eight_welcome_steps() {
        let mut wizard = WelcomeWizard::default();
        assert_eq!(wizard.current(), WelcomeStep::Bienvenida);
        for _ in 0..7 {
            wizard.next(false);
            wizard.tick(220, false);
            assert_eq!(wizard.transition_progress, 1.0);
        }
        assert_eq!(wizard.current(), WelcomeStep::Finalizacion);
        wizard.next(true);
        assert!(wizard.completed);
    }
}
