use cost_bubble_core::pricing::{lookup, parse_litellm};
use serde_json::Value;
use std::{env, fs, io};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = env::args().nth(1).ok_or("expected a snapshot path")?;
    let mut snapshot: Value = serde_json::from_slice(&fs::read(&path)?)?;
    let live = parse_litellm(&serde_json::from_reader(io::stdin().lock())?);
    for (model, entry) in snapshot.as_object_mut().ok_or("expected a catalog")? {
        if let Some(prices) = lookup(Some(model), &live) {
            if !prices.speeds.is_empty() {
                entry["speeds"] = serde_json::to_value(&prices.speeds)?;
            }
        }
    }
    fs::write(path, serde_json::to_vec(&snapshot)?)?;
    Ok(())
}
