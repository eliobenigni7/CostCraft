# Agents propose, people approve, and only structure travels

An agent reaches CostCraft through `costcraft-cli mcp`. It can read the model and results and ask the engine what a change would do. It cannot change a document: its only output is a proposal, a JSON file with commands, a reason, evidence and what it could not settle. The user sees the effect on the figures and approves it as one undoable change, recorded under both names. An approved classification becomes an ordinary rule, so next month needs no agent.

The server refuses to start without a folder to read from and one to write to. Ledger lines and their values are withheld unless the user starts it with `--share-ledger-lines`, because the agent may run in someone else's cloud.

The same care applies between clients. A template is a copy of a model without cost objects, data, history, source profiles or rules that name an object. Saving one lists what was left out and every value still written in its rules, because a vendor name in a condition is client data too. Templates are copied into a new file, never linked: a file is always complete on its own.

## Considered options

- **Let an agent change the document, with undo.** Less friction, but hundreds of accepted changes would never be read.
- **Keep proposals inside the document.** One file, but the agent would then write to it, and two writers can lose each other's work.

## Consequences

- Withholding protects against sending ledger values by accident, not against an agent set on finding them: by previewing one rule after another it can test whether a value exists and what it costs. Whoever cannot accept that should give the agent a file without the sensitive source.
- An improved template does not reach files made from it earlier.
- The bundled classification is a small original one. Users import a taxonomy they are entitled to use from a CSV file.
