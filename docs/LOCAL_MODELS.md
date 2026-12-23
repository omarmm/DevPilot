# Local Models (Ollama)

The Local Models page reads Ollama through its loopback API (127.0.0.1:11434): `/api/tags`, `/api/ps`, `/api/version` and `/api/show` (capabilities, context length). Downloads and removals run the `ollama` CLI as tasks after the user confirms the exact command.

## Fit estimate
Needs = model size x 1.15 + 512 MB (weights plus KV cache and runtime overhead).
- Fits in GPU: free-or-total VRAM covers the need.
- Partly on CPU: VRAM plus 80% of RAM covers it; it runs, but slower.
- CPU only: no GPU, and 80% of RAM covers it.
- Not enough free memory: the machine could run it, but the model size plus 512 MB is more than the VRAM, available RAM and free swap at this moment. Memory held by models Ollama has loaded counts as available, because Ollama unloads them when it needs the space. DevPilot asks before it runs a test on such a model.
- Too large: not suggested.

If Ollama goes away while a test is running, DevPilot says that it stopped, and names memory as the probable cause only when the estimate made just before the test was short of memory. Otherwise it points to `journalctl -u ollama`.

Hardware comes from `/proc/meminfo`, `nvidia-smi` and AMD sysfs (`/sys/class/drm`). Intel and Apple GPUs are not detected. These are estimates: context length, concurrent apps and quantization change real usage.

## Catalogue
`crates/devpilot-core/src/domain/model_catalog.json` lists suggested models with approximate sizes and capabilities. Installed models always use the sizes and capabilities Ollama reports. Model names are validated before any command runs.

## Limits
Only the default Ollama port is supported. There is no unload (`ollama stop`) action yet. Status: Ported (automated tests); not yet Verified on a real machine with Ollama.

## Moving a model to another computer
Export copies the model's manifest and blobs into `<folder>/DevPilot-Ollama-Models` using Ollama's own layout (`manifests/`, `blobs/`), so the folder can also be copied by hand. Import reads that layout, skips installed models, refuses incomplete ones, and checks each blob's SHA-256 (the digest in its file name) while copying through a `.partial` file. If Ollama's folder is not writable by the user (system service install), the files are checked first and then copied in one `pkexec` call that runs a fixed script and sets the folder owner's uid/gid; values are passed as arguments, never as script text. Space is checked before copying. Status: Ported (automated tests); not yet Verified with a real USB drive.

## Performance settings
A model that does not fit in VRAM runs its remaining layers on the CPU from system RAM, which is much slower (disk is only touched when RAM runs out, and is slower still). Besides a smaller model or quantization, two settings give the GPU more room:
- **KV cache precision** (`OLLAMA_KV_CACHE_TYPE`, needs `OLLAMA_FLASH_ATTENTION=1`): q8_0 is about half the f16 size, q4_0 about a quarter with some quality loss.
- **Default context length** (`OLLAMA_CONTEXT_LENGTH`): the cache grows with the context.

DevPilot estimates the cache from the model's own fields (`block_count`, `head_count_kv`, key length or embedding size) as `2 x layers x kv_heads x head_dim x 2 bytes` per token at f16, and compares weights + cache + 400 MB with total VRAM. It is an estimate: runtime buffers and other programs also use VRAM. `OLLAMA_NUM_PARALLEL` and `OLLAMA_MAX_LOADED_MODELS` stop several requests or models from sharing memory.

Settings are written to `/etc/systemd/system/ollama.service.d/devpilot.conf` by one `pkexec` call that runs a fixed script (the file text is an argument), then `systemctl daemon-reload` and `systemctl restart ollama`. DevPilot then reads the service's Environment and reports if another drop-in overrides a value. Restarting unloads models currently in memory. Status: Ported (automated tests); not yet Verified against a real Ollama service.

## Installing Ollama
"Install Ollama" runs Ollama's official installer in a visible terminal: it downloads `https://ollama.com/install.sh` to a file first (so a failed download never runs half a script) and then runs it. The installer asks for the administrator password itself, creates the `ollama` user and systemd service. DevPilot only reads the hardware to explain what will happen: a working NVIDIA driver means CUDA; an NVIDIA card without `nvidia-smi` is flagged because Ollama would fall back to CPU; AMD GPUs add the ROCm download; otherwise CPU only. The installer is Ollama's script, not DevPilot's, so its steps can change. Status: Ported (automated tests); not yet Verified on a real machine.

## Trying a model
Each installed model has **Try it**. It sends one prompt to `/api/chat` (not streamed, at most 300 tokens, low temperature) and reports the answer, tokens per second (`eval_count / eval_duration`), load time, and the share of the model in GPU memory from `/api/ps`. Models with a thinking mode are called with thinking off so the check stays short. **Test tools** offers a `get_weather` tool and passes only if the model actually calls it. **Test vision** sends a 16x16 red PNG and passes if the answer says red. These checks are small sanity tests, not benchmarks of quality; they run on 127.0.0.1 only and store nothing. The first run loads the model, which can take minutes on a CPU, and cannot be interrupted once Ollama has the request.

**Try an image** sends your own picture to a vision model: paste it with Ctrl+V or choose a PNG, JPEG or WebP file. DevPilot scales it so the longest edge is at most 1024 pixels, converts it to JPEG (which drops metadata) and allows up to 500 tokens of answer. The picture goes only to Ollama on 127.0.0.1 and is not written to disk; it stays in memory while the page is open so you can try it on another model. The clipboard is read only when you paste. That goes through GTK, because WebKitGTK does not give pasted images to web pages. The prompt ideas are starting points: DevPilot does not check whether a JSON answer or a zoom area is correct. Image runs are not kept as a model's last speed test.

### Reading the result
The rating comes only from tokens per second: 40 or more is Fast, 20 or more Comfortable, 8 or more Usable, 3 or more Slow, below that Very slow. People read at roughly 5 to 8 tokens per second, so these are comfort thresholds for interactive use, not a measure of answer quality. Fewer than 10 generated tokens is too short to rate. DevPilot also compares the share of the model that Ollama reports in GPU memory with the memory estimate and says when they disagree. The latest chat test of each model is kept in `~/.config/devpilot/model-tests.json` (speed, rating, date) so you can compare models on the same computer; tool and vision checks are not stored.
