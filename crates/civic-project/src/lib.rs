//! Civic OS Phase 11 — projections (mission §§25, 26, 31-A,
//! 32 Phase 11).
//!
//! A projection is a pure read-side computation over a
//! tenant's committed state and its receipt chain. This
//! crate is the client layer the mission describes in §25:
//! "Implement clients as presentations of capability. No
//! client contains canonical business rules."
//!
//! The no-authority property is by construction, not by
//! discipline:
//!
//! - The only handle this crate accepts is [`ReadView`], an
//!   immutable borrow of a kernel (`&Kernel<S>`). Every
//!   mutation path in the kernel — `execute`, `import_op`,
//!   the store's `commit_*` methods — requires `&mut`, and
//!   no code here can obtain one.
//! - What a projection reads is what the kernel offers a
//!   reader: the tenant-filtered receipt export
//!   (`Kernel::export_receipts`), the read questions
//!   (`Kernel::published_content`, `Kernel::sync_state`),
//!   and the store's `&self` getters reached through the
//!   kernel's shared store reference. A projection cannot
//!   widen any of those: the published question still
//!   answers only from the publish pointer, the posture
//!   question still fences by tenant.
//! - A projection writes nothing: not to the store, not to
//!   the receipt chain, not to a cache inside the kernel.
//!   Its output is a value the caller owns.
//!
//! Tenant presentation — vocabulary, document kinds, named
//! places and organizations — arrives as DATA (a
//! [`pack::WorldPack`]), never as code. Nothing in this
//! crate or in `civic-core` names a tenant: the same
//! projection functions render any tenant whose state the
//! kernel holds, and the pack that describes one tenant is
//! interchangeable with the pack that describes another.

pub mod pack;
pub mod radio;
pub mod view;

pub use pack::WorldPack;
pub use radio::{RadioStream, StreamEntry};
pub use view::{CommunityView, ProjectionError, ReadView};
