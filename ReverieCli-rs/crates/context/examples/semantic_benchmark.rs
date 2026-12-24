//! Replay fixed inputs with real local models. JSONL keeps cold and warm calls separate.
//! Usage: semantic_benchmark BUNDLE DIGEST FIXTURE THREADS PASSES [DATABASE]
//! A fixture is [{"id":"case","query":"...","documents":["...", ...]}].
//! Exactly 16 documents are required for isolated inference; DATABASE replays hybrid retrieval.
use reverie_context::{
    ContextEngine, Result,
    inference::{Device, LocalModels},
    resources,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, path::Path, time::Instant};

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn main() -> Result<()> {
    let args = std::env::args().collect::<Vec<_>>();
    if !(6..=7).contains(&args.len()) {
        return Err("Expected BUNDLE DIGEST FIXTURE THREADS PASSES [DATABASE].".into());
    }
    let bytes = fs::read(&args[3])?;
    let cases: Vec<Value> = serde_json::from_slice(&bytes)?;
    let passes: usize = args[5].parse()?;
    if cases.is_empty() || passes == 0 {
        return Err("Cases and passes must be nonempty.".into());
    }
    let started = Instant::now();
    let bundle = resources::verify(Path::new(&args[1]), &args[2], &|| false)?;
    let verified_ms = started.elapsed().as_secs_f64() * 1000.0;
    let models = LocalModels::new(bundle, Device::Cpu, args[4].parse()?)?;
    let engine = args
        .get(6)
        .map(|database| ContextEngine::from_database(Path::new(database)))
        .transpose()?;
    println!(
        "{}",
        json!({"phase":"setup","fixture_sha256":digest(&bytes),"manifest_sha256":args[2],"verified_ms":verified_ms,"models":models.status()?,"mode":if engine.is_some(){"hybrid"}else{"inference"}})
    );
    for pass in 0..passes {
        for case in &cases {
            let query = case["query"].as_str().ok_or("Case query is required.")?;
            if let Some(engine) = &engine {
                let start = Instant::now();
                let hits = engine.query_hybrid(&models, query, 10, 12000, &|| false)?;
                let ms = start.elapsed().as_secs_f64() * 1000.0;
                println!(
                    "{}",
                    json!({"phase":"hybrid","pass":pass,"id":case["id"],"ms":ms,"hits":hits})
                );
            } else {
                let documents = case["documents"]
                    .as_array()
                    .ok_or("Case documents are required.")?
                    .iter()
                    .map(|value| value.as_str().map(str::to_owned).ok_or("Invalid document."))
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                if documents.len() != 16 {
                    return Err("Inference cases must contain exactly N=16 documents.".into());
                }
                let start = Instant::now();
                let vectors = models.embed(&[query.to_owned()], true, &|| false)?;
                let embedding_ms = start.elapsed().as_secs_f64() * 1000.0;
                let start = Instant::now();
                let scores = models.rerank(query, &documents, &|| false)?;
                let reranking_ms = start.elapsed().as_secs_f64() * 1000.0;
                println!(
                    "{}",
                    json!({"phase":"inference","pass":pass,"id":case["id"],"embedding_ms":embedding_ms,"reranking_ms":reranking_ms,"vectors_sha256":digest(&serde_json::to_vec(&vectors)?),"scores":scores})
                );
            }
        }
    }
    eprintln!("{}", models.status()?);
    Ok(())
}
