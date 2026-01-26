//! 存储层模块
//!
//! 提供数据持久化能力，当前实现为内存存储。

mod memory;

pub use memory::TodoStore;
