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
