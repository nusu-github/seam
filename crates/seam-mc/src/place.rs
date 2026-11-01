//! Where a value lives on the game's side: a score, or a path in storage.

/// A score holder and objective.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Score {
    pub holder: String,
    pub objective: String,
}

impl Score {
    pub fn new(holder: impl Into<String>, objective: impl Into<String>) -> Self {
        Self {
            holder: holder.into(),
            objective: objective.into(),
        }
    }

    /// `<holder> <objective>`, as `scoreboard players` takes it.
    pub fn render(&self) -> String {
        format!("{} {}", self.holder, self.objective)
    }
}

/// `storage <id> <path>`: a value in NBT storage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Nbt {
    pub storage: String,
    pub path: String,
}

impl Nbt {
    /// `storage <id> <path>`, as `data` takes it.
    pub fn render(&self) -> String {
        format!("storage {} {}", self.storage, self.path)
    }
}
