package com.trendyol.stove.system.abstractions

import kotlin.time.Duration

/** An observer's transport stays alive through cleanup and closes after the final run event. */
interface RunObserver : PluggedSystem {
  /** Closes the observer with a caller-specified inactivity limit, if supported. */
  fun close(gracefulTerminationWait: Duration): Unit = close()
}
