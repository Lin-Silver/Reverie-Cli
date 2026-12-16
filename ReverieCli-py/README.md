# Reverie CLI Python 2.5.5 — frozen compatibility source

Python 2.5.5 is the historical compatibility baseline. Current `main` develops the Rust **3.0.0-dev** kernel and its Electron host. For a coherent Python product checkout use the [Reverie-Cli-py archive branch](https://github.com/Lin-Silver/Reverie-Cli/tree/Reverie-Cli-py); do not pair its kernel with current Rust Desktop scripts.

## Source setup

The historical package requires Python 3.10 or newer. From the frozen project root:

```powershell
python -m venv .venv
.\.venv\Scripts\python.exe -m pip install -e ".\ReverieCli-py[dev]"
.\.venv\Scripts\reverie.exe --version
.\.venv\Scripts\reverie.exe --help
```

On Unix use `.venv/bin/python` and `.venv/bin/reverie`. Model operation requires valid endpoint configuration and any necessary credentials. The source [setup.py](setup.py), [entry point](reverie/__main__.py) and Python help catalog own the supported dependencies and flags.

## Historical manuals and evidence

- [Python documentation index](../docs/legacy/README.md), [commands](../docs/legacy/python-cli.md), [configuration](../docs/legacy/python-configuration.md), [development/build](../docs/legacy/python-development.md), [import API examples](../docs/legacy/python-api.md).
- [AiO and conversations](../docs/AIO_CONVERSATIONS.md), [Computer Use](../docs/COMPUTER_USE.md), [Writer](../docs/writer_mode.md), [WStyle](../docs/WSTYLE.md), [Skills](../docs/SKILLS.md), and [Context/MemoryOS](../docs/CONTEXT_ENGINE_MEMORY.md) label their Rust and Python sections separately.
- [Python Engine](../docs/engine/reverie_engine_user_guide.md) and [modeling](../docs/engine/reverie_gamer_modeling_pipeline.md) describe this repository's old in-process game runtime; they do not document the independent Reverie Engine editor.
- [Python 2.5.5 Release](../docs/releases/v2.5.5.md) records present asset availability separately from [historical release verification](../docs/releases/v2.5.5-verification.md) and the [original closeout matrix](../tasks/python-2.5.5-closeout/acceptance.md).

The final reissue used a Python Context Engine shared by CLI/SDK/Desktop, separate from the original mixed release's Rust worker. Historical source IDs and checks are preserved; Git history was subsequently rewritten, so a recorded old object is not an assertion that its original GitHub commit link remains available. Official Live2D/Cubism is excluded from current distribution; retained old plans do not restore that scope.

First-party code is under the repository [MIT license](../LICENSE). Keep third-party source and license notices when reproducing historical packages. Return to the [current project documentation](../docs/README.md) for Rust development.
