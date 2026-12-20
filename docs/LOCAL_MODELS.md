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
