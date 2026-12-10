## Add the parser dependency

Declare `bpaf` in the root `[workspace.dependencies]`, then add it and `thiserror` to the `stask` dependencies for the parser and its typed registration errors.

```toml
[dependencies]
bpaf.workspace = true
thiserror.workspace = true
template-core.workspace = true
template-stask.workspace = true
```
