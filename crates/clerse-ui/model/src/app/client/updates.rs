use clerse_protocol::{Can, DaemonVersion, MachineId, Place};

#[derive(Debug, Clone, Default)]
pub struct Told {
    pub machine: Option<MachineId>,
    pub at: Option<Place>,
}

impl Told {
    pub fn by(version: &DaemonVersion) -> Told {
        let numbers = version.can.contains(&Can::Numbers);
        Told {
            machine: version.machine.as_ref().map(|m| m.id.clone()),
            at: version.at.clone().filter(|_| numbers),
        }
    }
}

#[cfg(test)]
mod tests;
