pub mod cargo;
pub mod check_deps;
pub mod check_docs;
pub mod check_target_purity;
pub mod files;
pub mod git;
pub mod json;
pub mod landed;
pub mod pin;
pub mod pins;
pub mod sha256;
pub mod sync;
pub mod workshop;

pub enum Stop {
    Failed,
    Told(u8),
    Because(String),
}

impl From<String> for Stop {
    fn from(why: String) -> Stop {
        Stop::Because(why)
    }
}

pub type Done = Result<(), Stop>;

pub fn stop<T>(why: impl Into<String>) -> Result<T, Stop> {
    Err(Stop::Because(why.into()))
}
