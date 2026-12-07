import Dispatch

/// Runs synchronous work, such as a call into the Rust core, on a GCD thread.
///
/// The cooperative pool has one thread per core and never adds more, so blocking work there stalls
/// every other task until it returns. GCD's global queues start another thread when one blocks.
func runBlocking<T: Sendable>(_ work: @escaping @Sendable () -> T) async -> T {
  await withCheckedContinuation { continuation in
    DispatchQueue.global(qos: .userInitiated).async { continuation.resume(returning: work()) }
  }
}
