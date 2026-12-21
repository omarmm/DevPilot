# Local Models (Ollama)

The Local Models page reads Ollama through its loopback API (127.0.0.1:11434): `/api/tags`, `/api/ps`, `/api/version` and `/api/show` (capabilities, context length). Downloads and removals run the `ollama` CLI as tasks after the user confirms the exact command.

## Fit estimate
Needs = model size x 1.15 + 512 MB (weights plus KV cache and runtime overhead).
- Fits in GPU: free-or-total VRAM covers the need.
- Partly on CPU: VRAM plus 80% of available RAM covers it; it runs, but slower.
- CPU only: no GPU, and 80% of RAM covers it.
- Too large: not suggested.

Hardware comes from `/proc/meminfo`, `nvidia-smi` and AMD sysfs (`/sys/class/drm`). Intel and Apple GPUs are not detected. These are estimates: context length, concurrent apps and quantization change real usage.

## Catalogue
`crates/devpilot-core/src/domain/model_catalog.json` lists suggested models with approximate sizes and capabilities. Installed models always use the sizes and capabilities Ollama reports. Model names are validated before any command runs.

## Limits
Only the default Ollama port is supported. There is no unload (`ollama stop`) action yet. Status: Ported (automated tests); not yet Verified on a real machine with Ollama.

## Moving a model to another computer
Export copies the model's manifest and blobs into `<folder>/DevPilot-Ollama-Models` using Ollama's own layout (`manifests/`, `blobs/`), so the folder can also be copied by hand. Import reads that layout, skips installed models, refuses incomplete ones, and checks each blob's SHA-256 (the digest in its file name) while copying through a `.partial` file. If Ollama's folder is not writable by the user (system service install), the files are checked first and then copied in one `pkexec` call that runs a fixed script and sets the folder owner's uid/gid; values are passed as arguments, never as script text. Space is checked before copying. Status: Ported (automated tests); not yet Verified with a real USB drive.
