# Stock egui 0.37, without the suite's shared crates for now

The desktop app uses egui 0.37, the version every native Craft app uses. It does not depend on `craft-libs`: that needs forks of egui and winit, has no release, and moved by thousands of commits in a week. The theme and widgets sit in two modules of the app, so adopting the shared ones means changing those.

The workspace has four crates. `costcraft-core` holds the model, the commands and the engine, with no I/O and no UI. `costcraft-io` holds files. The app and the CLI sit on top. The separate render crate planned earlier is left out until something other than the app has to draw.

## Consequences

- Joining the suite needs work we have not done: shared CI actions, `AGENTS.md`, translation keys and the shared widgets.
- Nothing below the app knows about egui, which keeps another front end or a server possible.
