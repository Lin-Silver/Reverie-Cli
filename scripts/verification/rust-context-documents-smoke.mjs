// Keep this entry point in lockstep with CI's exact index version, durable
// evidence readback and model-facing text projection checks.
if (process.argv.length !== 4) {
  throw Error('Usage: node rust-context-documents-smoke.mjs <new-release-exe> <new-output-directory>');
}
await import('./rust-context-documents-smoke-analysis-v7.mjs');
