//! macOS has the Swift app.

pub fn run(_: crate::core::Core) -> Result<(), Box<dyn std::error::Error>> {
    Err("on macOS, use the Swift app: run build.sh in the root of the repository".into())
}
