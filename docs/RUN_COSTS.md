# Runtime Cost Estimate

Pricing checked: 2026-07-14  
Source: [OpenAI GPT-5.6 Terra model page](https://developers.openai.com/api/docs/models/gpt-5.6-terra)

## Fully local Raw mode

- Provider/API charge: **$0**.
- Recording and transcription run locally. Audio is not uploaded.
- The app itself has no planned subscription, analytics service, hosted database, or mandatory backend.
- The user supplies ordinary disk space and electricity. Models use approximately 142 MiB (`base.en`) or 466 MiB (`small.en`) and are downloaded once unless replaced.

## Optional OpenAI cleanup

Cleanup is opt-in and sends transcript text only. The locked model is `gpt-5.6-terra`, currently priced at:

- Input: **$2.50 per 1 million tokens**.
- Cached input: **$0.25 per 1 million tokens**.
- Output: **$15.00 per 1 million tokens**.

The application does not rely on prompt caching for its estimate. A deliberately conservative example of 250 input tokens and 250 output tokens costs:

```text
(250 × $2.50 / 1,000,000) + (250 × $15.00 / 1,000,000)
= $0.004375
```

That is under half a US cent for that cleanup. One thousand cleanups of the same size would be approximately **$4.38**. Concise results may use fewer output tokens; long dictations cost proportionally more. Actual API billing wins over all UI estimates.

## Costs not included

- Developer ID, notarization program membership, Windows code-signing certificates, and distribution infrastructure are release/business costs, not per-dictation runtime costs.
- Codex development-session charges depend on the account/plan used to build the product and are separate from VoiceFlow runtime costs.
- Network-provider charges for downloading a model are outside the app.

Pricing is external and may change. Refresh this file and the in-app estimate table before each release.
