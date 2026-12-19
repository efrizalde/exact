package android.net

class Uri(val text: String) {
    companion object {
        fun parse(text: String) = Uri(text)
        fun fromParts(scheme: String, name: String, fragment: String?): Uri {
            check(fragment == null)
            return Uri("$scheme:$name")
        }
    }

    fun normalizeScheme() = Uri(text.substringBefore(':').lowercase() + ":" + text.substringAfter(':'))
}
