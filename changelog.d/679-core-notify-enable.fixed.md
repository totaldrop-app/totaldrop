- **Core, Linux:** Enable `tokio::sync::Notify` waiters before flag and lock
  checks during transfer shutdown and port-release waits so concurrent
  `notify_waiters()` wakeups cannot be lost (#679).
