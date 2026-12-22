# Keyless gateway client (migration)

The existing DreamApiPool owns admission, catalogs, cooldowns and Discovery. Set BLACKCHPOK_KEYLESS_CONFIG to an operator-owned JSON file, or BLACKCHPOK_KEYLESS_PROVIDERS to a JSON array. Example candidate (not a verified free offer):

```json
[{"name":"llm7","base_url":"https://api.llm7.io/v1","default_model":"","supports_tools":false,"timeout":30}]
```

Only canonical public HTTPS OpenAI-compatible bases are accepted. Existing Discovery admission must pass; a configuration entry is not permission to send private prompts. No credential is supplied, and a 401/403 is not bypassed. LLM7's current public site advertises keyed paid access; verify actual anonymous availability. Legacy Pollinations URLs and Zen are not assumed free/keyless. Existing migration parallel dispatch remains independent; fallback is for one logical completion, not a replacement for parallel work.

```python
from blackchpok_ide.web_ai import DreamApiPool
pool = DreamApiPool(migration_reviews=True)
pool.maintain()
print(pool.keyless_complete())  # fixed synthetic probe, rotate admitted endpoints
```

A trusted caller may supply a disclosure-policy callback authorize(row,payload) and permission callback allowed(row). Never authorize private source, credentials or agent tool schemas merely because a server is reachable. Tools require explicit supports_tools and valid returned proposals; they are never executed here. Streaming on_delta receives text only; after a prefix is exposed, failure is reported rather than mixing providers. Migration's existing public Git blob gate remains in the actual translation path. The migration worker still uses independent jobs and its existing telemetry. No SDK dependency required.

For a capability test use `pool.keyless_complete(tools=[KEYLESS_TOOL])` with KEYLESS_TOOL imported from web_ai. It forces the synthetic echo proposal, never executes it. For authorized ordinary requests, tool_choice="auto" permits text answers; a required call must return a valid proposal. Tool-specific failure does not quarantine otherwise working text completions. The persisted migration endpoint switch is also enforced by fallback when discovery_store is configured.
