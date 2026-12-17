# Migration glossary

| Original term | Meaning | Rust representation |
| --- | --- | --- |
| ChatStore | Persistent JSON documents by validated key | `store::Store` |
| Library | Chat index, folders, lifecycle and drafts | `model::Library` |
| Provider | Model transport and credentials | `providers::ProviderConfig` |
| Thread | Ordered messages in a conversation | `model::Conversation` |
| Temporary chat | Conversation that must not persist | `model::Chat::temporary` |
| ASK | Agent permissions requiring explicit user approval | Native approval flow (open) |
| Basalt | Local inference provider and default volcanic theme | Provider transport / `theme::Palette` |
