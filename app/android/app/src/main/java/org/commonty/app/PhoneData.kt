// What the phone's collectors (Collect.kt) read, shaped for the backup
// (app/backup/src/phone.rs): contacts as vCard 4, text messages grouped into
// conversations. Nothing here touches Android, so it runs on a plain JVM
// (app/android/test/PhoneDataTest.kt)
package org.commonty.app

object PhoneData {
    /** One text message: the other side's address, whose it is, when (milliseconds) */
    class Sms(val address: String, val me: Boolean, val text: String, val timeMs: Long)

    /** The messages with one person or number, oldest first; times in seconds */
    class Conversation(val who: String, val msgs: List<Sms>)

    // RFC 6350 text values: a backslash, a comma, a semicolon and a line break are written escaped
    fun escape(s: String): String {
        val out = StringBuilder(s.length + 8)
        for (c in s) {
            when (c) {
                '\\' -> out.append("\\\\")
                ',' -> out.append("\\,")
                ';' -> out.append("\\;")
                '\n' -> out.append("\\n")
                '\r' -> {}
                else -> out.append(c)
            }
        }
        return out.toString()
    }

    /** One contact as a vCard 4.0 card, the lines ended CRLF as the format says */
    fun vcard(name: String, phones: List<String>, emails: List<String>): String {
        val sb = StringBuilder("BEGIN:VCARD\r\nVERSION:4.0\r\n")
        sb.append("FN:").append(escape(name)).append("\r\n")
        for (p in phones.map { it.trim() }.filter { it.isNotEmpty() }.distinct()) sb.append("TEL:").append(escape(p)).append("\r\n")
        for (e in emails.map { it.trim() }.filter { it.isNotEmpty() }.distinct()) sb.append("EMAIL:").append(escape(e)).append("\r\n")
        return sb.append("END:VCARD\r\n").toString()
    }

    /** Cards of every contact that has a name or a number; one without either is not a contact */
    fun vcards(contacts: List<Triple<String, List<String>, List<String>>>): String =
        contacts.filter { (n, p, _) -> n.isNotBlank() || p.any { it.isNotBlank() } }
            .joinToString("") { (n, p, e) -> vcard(n.ifBlank { p.first { it.isNotBlank() }.trim() }, p, e) }

    /** The same person or number written two ways ("+1 508-555-0111", "+15085550111") is one */
    fun key(address: String): String {
        val kept = address.filter { it.isDigit() || it == '+' }
        return if (kept.any { it.isDigit() }) kept else address.trim().lowercase()
    }

    /**
     * Messages grouped by who they are with, each conversation oldest first and
     * the newest conversation first. `names` gives a contact's name for a key
     * (see key()), when there is one: otherwise the number is the name
     */
    fun conversations(all: List<Sms>, names: Map<String, String>): List<Conversation> =
        all.groupBy { key(it.address) }
            .map { (k, list) ->
                val shown = names[k] ?: list.first().address.trim().ifEmpty { "Unknown" }
                Conversation(shown, list.sortedBy { it.timeMs })
            }
            .sortedByDescending { c -> c.msgs.last().timeMs }
}
