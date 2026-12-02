package stove.cucumber.example.audit

/** Deliberately reissues a full batch of audit receipts and keeps them after the reservation completes. */
class ReservationAudit {
  private class Receipt(val sku: String, val quantity: Int, val fingerprint: Long)

  private val archive = mutableListOf<Array<Receipt>>()

  @Synchronized
  fun record(sku: String, quantity: Int) {
    if (archive.size >= 2) return // Bound the demo even if the application receives extra requests.
    val seed = sku.hashCode().toLong() + quantity
    archive.add(Array(512 * 1024) { Receipt(sku, quantity, fingerprint(seed + it)) })
  }

  private fun fingerprint(seed: Long): Long {
    var hash = seed
    repeat(4096) { hash = (hash xor (hash ushr 13)) * 31 }
    return hash
  }
}
