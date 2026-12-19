package android.util

object Log {
    fun w(tag: String, message: String) {
        check(tag == "Exact")
        check("org.exact.settings" !in message && "example.com" !in message)
    }
}
