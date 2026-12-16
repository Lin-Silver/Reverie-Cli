# Python import API examples

> Historical Python 2.5.5 source examples, retained from the former project README. They do not describe Rust entry points. Run against the frozen Python branch; no model or file operation in these examples was executed during the documentation audit.

## Session API

```python
from pathlib import Path
from reverie.session.manager import SessionManager

manager = SessionManager(
    base_dir=Path(".reverie"),
    project_root=Path("."),
    memory_indexer=None,
    always_new_session=False,
    refresh_memory_index_on_save=True,
)

# Create a new session
session = manager.create_session(name="Feature Implementation")

# Save current session
manager.save_session(session)

# Load by ID
loaded = manager.load_session("20240115_143022_123456")

# List all sessions for this workspace
sessions = manager.list_sessions()

# Check rotation threshold
needs_rotation = manager.check_rotation_needed(current_tokens=200000, max_tokens=262144)

# Rotate with working memory
new_session = manager.rotate_session(
    working_memory="User is implementing auth module. Completed JWT setup.",
    reason="Token threshold reached",
    handoff_packet={"data": {"completed_tasks": ["JWT", "refresh tokens"]}},
)
```

### Provider Model Catalog (Python API)

Each built-in source exposes a model catalog and config normalization functions:

```python
# NVIDIA
from reverie.nvidia import (
    get_nvidia_model_catalog,
    get_nvidia_model_metadata,
    build_nvidia_runtime_model_data,
    default_nvidia_config,
    normalize_nvidia_config,
    resolve_nvidia_api_key,
    get_nvidia_thinking_options,
)

catalog = get_nvidia_model_catalog()  # List of model dicts
metadata = get_nvidia_model_metadata("meta/muse-glimmer-30b")

# ModelScope
from reverie.modelscope import (
    get_modelscope_model_catalog,
    get_modelscope_model_metadata,
    build_modelscope_runtime_model_data,
    default_modelscope_config,
    normalize_modelscope_config,
    resolve_modelscope_openai_base_url,
    resolve_modelscope_api_key,
)

# Codex
from reverie.codex import (
    build_codex_runtime_model_data,
    detect_codex_cli_credentials,
    default_codex_config,
    normalize_codex_config,
)

# AIHubMix
from reverie.aihubmix import (
    build_aihubmix_runtime_model_data,
    default_aihubmix_config,
    normalize_aihubmix_config,
    get_aihubmix_model_catalog,
)

# Agnes
from reverie.agnes import (
    build_agnes_runtime_model_data,
    default_agnes_config,
    normalize_agnes_config,
    get_agnes_model_catalog,
)

# SenseNova
from reverie.sensenova import (
    build_sensenova_runtime_model_data,
    default_sensenova_config,
    normalize_sensenova_config,
    get_sensenova_model_catalog,
)

# Gemini
from reverie.gemini import default_gemini_config, get_gemini_model_catalog
```

### External Model Sources Registry

```python
from reverie.config import EXTERNAL_MODEL_SOURCES, SUPPORTED_ACTIVE_MODEL_SOURCES

# All external (non-standard) model sources
print(EXTERNAL_MODEL_SOURCES)

# All supported active model source values (includes "standard")
print(SUPPORTED_ACTIVE_MODEL_SOURCES)
```

### Mode Normalization

```python
from reverie.modes import normalize_mode, get_mode_metadata, get_mode_tool_discovery_profile

mode = normalize_mode("atlas")  # → "reverie-atlas"
meta = get_mode_metadata("reverie-gamer")
profile = get_mode_tool_discovery_profile("reverie-gamer")
```
