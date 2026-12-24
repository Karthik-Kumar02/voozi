---
license: apache-2.0
base_model: Qwen/Qwen3-1.7B
base_model_relation: quantized
language:
- en
- hi
library_name: mlx
pipeline_tag: text-generation
tags:
- mlx
- dictation
- hinglish
---

# Voozi Mini 1

Voozi Mini cleans up raw speech-to-text: it removes fillers, applies self-corrections ("5, no wait, 6" becomes "6"), and fixes punctuation and capitals. It is the built-in cleanup model for [Voozi](https://github.com/Karthik-Kumar02/voozi), a private dictation app for Mac, and runs fully on the device.

- **Base:** [Qwen/Qwen3-1.7B](https://huggingface.co/Qwen/Qwen3-1.7B) at revision `70d244cc86ccca08cf5af4e1e306ecf908b1ad5e`, Apache-2.0.
- **Changes from the base:** LoRA fine-tune (rank 16, learning rate 1e-4), fused, then quantized to 4-bit for MLX. The license file is included.
- **Size:** 980 MB. Peak memory in our test: 1.6 GB.
- **Languages:** English, Hindi and Hinglish.

## Training data

5,430 synthetic examples, 95% of them dictation cleanup. A local Gemma 4 12B model wrote the clean text, and scripts corrupted it the way speech recognition does. Some self-correction examples are fully scripted. No user dictation was used.

The checkpoint is from iteration 3,500 of a planned 8,145. The run became unstable at about iteration 3,880, so the last healthy checkpoint was used.

## Results

All models ran through Voozi's own MLX engine. The hard and blind sets are synthetic and were written for this project; the blind set was sealed before training data was generated.

| Check | Voozi Mini (4-bit) | Gemma 4 E2B (4-bit) | Gemma 4 E4B (5-bit) |
| --- | --- | --- | --- |
| Hard cleanup, 45 cases (score) | 83.0 | 23.5 | 79.5 |
| Hard cleanup, serious failures | 1 | 5 | 5 |
| Blind cleanup, 100 cases (score) | 78.2 | 22.2 | 76.5 |
| Blind cleanup, serious failures | 2 | 15 | 14 |
| Real pipeline samples passed | 14/15 | 15/15 | 15/15 |
| Dictated instructions cleaned, not answered | 12/12 | 10/12 | 12/12 |
| Median cleanup time | 0.20 s | 0.22 s | 0.52 s |

## Limits

- Made for Voozi's cleanup prompt. It is not a chat model.
- English, Hindi and Hinglish only. Devanagari output is its weakest area.
- It can drop or change a word. Check important text before sending it.

## Published files

`Karthik-Kumar02/voozi-models`, folder `mlx-voozi-mini-1/`, commit `f12d0babe31a43e6b92b8dac0e0650c00a93155c`.

| File | Bytes | sha256 |
| --- | --- | --- |
| LICENSE | 11343 | `832dd9e00a68dd83b3c3fb9f5588dad7dcf337a0db50f7d9483f310cd292e92e` |
| README.md | 2210 | `0fc655118537c5c4f27aec91c71d4fe5e26c0ed4f53869f6a782d3c64cb4dc74` |
| chat_template.jinja | 4168 | `a55ee1b1660128b7098723e0abcd92caa0788061051c62d51cbe87d9cf1974d8` |
| config.json | 1021 | `60eef70aeb7fa7d1f9a6d45069cc7ff0f5a11139155a96aaf9d3991c5d24e58a` |
| generation_config.json | 239 | `2325da0f15bb848e018c5ae071b7943332e9f871d6b60e2ed22ca97d4cb993d2` |
| model.safetensors | 968080400 | `b574b9d3238c42b23310ddc77186add29de493bdc1189c7884fe294a708065c8` |
| model.safetensors.index.json | 49771 | `b2e5b0437ba3dd97c262018713af2fea5c010a8a95d6e24ee6dd045f4cac8ce0` |
| tokenizer.json | 11422650 | `be75606093db2094d7cd20f3c2f385c212750648bd6ea4fb2bf507a6a4c55506` |
| tokenizer_config.json | 728 | `5aa5069e1b0c0d623ce38e0df387e506b843e5c4d612a36d2e79e46a400e6450` |
