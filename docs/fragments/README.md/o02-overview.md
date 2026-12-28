## Overview

`tracing` collects structured events and spans in Rust programs with or without the Tokio runtime. This fork adds fallible subscriber registration, typed failure reporting, and a separate `Observer` role for components that record events without filtering them.
