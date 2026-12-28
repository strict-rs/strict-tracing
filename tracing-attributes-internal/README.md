<!-- Do not edit; generated file. -->

# `tracing-attributes-internal`

The implementation of `#[instrument]` parses attribute arguments, inspects a function, and expands it into tracing code. The `instrument` entry point accepts and returns `proc_macro2` token streams.

This separation lets tests exercise parsing and expansion as library operations. Use the re-exported attribute from `tracing` or `tracing-attributes` when instrumenting application code.
