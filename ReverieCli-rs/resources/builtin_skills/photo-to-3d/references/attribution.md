# Attribution

This skill adapts the methodology of **img2threejs** — https://github.com/img2threejs/img2threejs — which is distributed under the Apache License 2.0.

What is taken: the "reconstruction by code, not photogrammetry" premise, the locked pass order (blockout → structural → form → material → surface → lighting → interaction → optimization), the fail-closed render-and-review gate between passes, and the character track's shape (landmarks → camera-pose solve → de-lighting → texture projection → skeleton and geodesic skinning → five-stage hair → chirality gates).

Reverie adaptation updated 2026-12-16 against [release v2.5.0](https://github.com/img2threejs/img2threejs/releases/tag/v2.5.0) (commit `6717911d843785cbd9c7f5dadc2f1730c4fc4830`). This revision adapts the single-image route and editable detail review. The [Apache-2.0 license](Apache-2.0.txt) is included.

Reverie retains independent instructions and a local pass ledger. It adapts route selection, candidate comparisons and the optional GLB review method to the procedural workflow. No upstream Python modules, automated enforcement, external model integration, generator or authentication step is bundled. Collect images and diagnostics with the approved project harness and available Reverie tools. The reviewer must inspect the actual captures before locking a pass.
