// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

pub mod core;

pub use core::*;

#[cfg(feature = "tool-search-broad")]
pub mod search;
#[cfg(feature = "tool-search-broad")]
pub use search::*;
