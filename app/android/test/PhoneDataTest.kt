// The collectors' shaping, run on a plain JVM:
//   kotlinc app/android/app/src/main/java/org/commonty/app/PhoneData.kt app/android/test/PhoneDataTest.kt -include-runtime -d /tmp/pd.jar && java -jar /tmp/pd.jar
import org.commonty.app.PhoneData
import org.commonty.app.PhoneData.Sms

private var failed = 0
private fun check(what: String, ok: Boolean) { if (!ok) { failed++; println("FAIL: $what") } else println("ok: $what") }

fun main() {
    check("text is escaped", PhoneData.escape("a,b;c\\d\ne") == "a\\,b\\;c\\\\d\\ne")
    val v = PhoneData.vcard("Doe, Jane", listOf("+1 508 555 0111", " ", "+1 508 555 0111"), listOf("j@x.org"))
    check("a card is vCard 4 with CRLF", v == "BEGIN:VCARD\r\nVERSION:4.0\r\nFN:Doe\\, Jane\r\nTEL:+1 508 555 0111\r\nEMAIL:j@x.org\r\nEND:VCARD\r\n")
    val all = PhoneData.vcards(listOf(Triple("", listOf("555"), emptyList()), Triple("", emptyList(), emptyList()), Triple("Sam", emptyList(), emptyList())))
    check("a number alone names the card; nothing at all is no contact", all.contains("FN:555") && all.contains("FN:Sam") && all.split("BEGIN:VCARD").size == 3)
    check("one number written two ways is one key", PhoneData.key("+1 508-555-0111") == PhoneData.key("+15085550111"))
    check("a name is a key too", PhoneData.key(" Bank ") == "bank")
    val msgs = listOf(
        Sms("+15085550111", false, "Saturday?", 3000),
        Sms("+1 508-555-0111", true, "Yes", 5000),
        Sms("Bank", false, "Code 1234", 9000),
        Sms("+15085550111", false, "Hi", 1000),
    )
    val c = PhoneData.conversations(msgs, mapOf(PhoneData.key("+15085550111") to "Sam"))
    check("two conversations", c.size == 2)
    check("newest first", c[0].who == "Bank" && c[1].who == "Sam")
    check("oldest first inside, the number joined", c[1].msgs.map { it.text } == listOf("Hi", "Saturday?", "Yes"))
    check("who sent it is kept", c[1].msgs.map { it.me } == listOf(false, false, true))
    check("no name: the address", PhoneData.conversations(listOf(Sms(" ", false, "x", 1)), emptyMap())[0].who == "Unknown")
    if (failed > 0) { println("$failed failed"); System.exit(1) }
    println("all passed")
}
