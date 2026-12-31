// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

pub mod accessibility;
pub mod element;
pub mod rank;
pub mod snapshot;
pub mod text;

pub use element::{ElementDescriptor, ElementSource, PixelRect, ScreenElement, WindowInfo};
pub use rank::{rank_elements, RankQuery, RankedElement};
pub use snapshot::{capture_snapshot, ScreenSnapshot};
