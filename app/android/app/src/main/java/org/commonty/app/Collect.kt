// What the person sees as theirs on the phone, read for a backup
// (device-backups.md, Phones): contacts kept on the phone itself, text
// messages, the call log, the installed apps. Each needs its own permission;
// one the person did not give is left out, not faked, and said in "left_out".
// The shaping (vCard, conversations) is PhoneData.kt; this is the part that
// asks Android, read on a phone or the emulator
package org.commonty.app

import android.Manifest
import android.content.Context
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import android.net.Uri
import android.provider.CallLog
import android.provider.ContactsContract
import android.provider.Telephony
import androidx.core.content.ContextCompat
import org.json.JSONArray
import org.json.JSONObject

object Collect {
    val PERMISSIONS = arrayOf(Manifest.permission.READ_CONTACTS, Manifest.permission.READ_CALL_LOG, Manifest.permission.READ_SMS)

    private fun allowed(context: Context, permission: String) =
        ContextCompat.checkSelfPermission(context, permission) == PackageManager.PERMISSION_GRANTED

    /** `{ contacts, conversations, calls, apps, left_out }`: only what was allowed and read */
    fun read(context: Context): JSONObject {
        val out = JSONObject()
        val leftOut = JSONArray()
        if (allowed(context, Manifest.permission.READ_CONTACTS)) {
            val cards = PhoneData.vcards(contacts(context))
            if (cards.isNotEmpty()) out.put("contacts", cards)
        } else leftOut.put("contacts")
        if (allowed(context, Manifest.permission.READ_SMS)) {
            val names = if (allowed(context, Manifest.permission.READ_CONTACTS)) contactNames(context) else emptyMap()
            val convs = JSONArray()
            for (c in PhoneData.conversations(messages(context), names)) {
                val msgs = JSONArray()
                for (m in c.msgs) msgs.put(JSONObject().put("me", m.me).put("text", m.text).put("time", m.timeMs / 1000))
                convs.put(JSONObject().put("who", c.who).put("msgs", msgs))
            }
            if (convs.length() > 0) out.put("conversations", convs)
        } else leftOut.put("messages")
        if (allowed(context, Manifest.permission.READ_CALL_LOG)) {
            val calls = calls(context)
            if (calls.length() > 0) out.put("calls", calls)
        } else leftOut.put("calls")
        // the app list needs no permission the person grants: QUERY_ALL_PACKAGES is in the manifest
        val apps = apps(context)
        if (apps.length() > 0) out.put("apps", apps)
        return out.put("left_out", leftOut)
    }

    private fun query(context: Context, uri: Uri, columns: Array<String>, where: String? = null, args: Array<String>? = null, order: String? = null) =
        context.contentResolver.query(uri, columns, where, args, order)

    // name and numbers and addresses of the contacts kept on the phone itself:
    // a contact that belongs to an account (Google's, say) comes back through
    // that account, so it is not copied here
    private fun contacts(context: Context): List<Triple<String, List<String>, List<String>>> {
        val local = ArrayList<Long>()
        query(context, ContactsContract.RawContacts.CONTENT_URI, arrayOf(ContactsContract.RawContacts._ID),
            "${ContactsContract.RawContacts.ACCOUNT_TYPE} IS NULL AND ${ContactsContract.RawContacts.DELETED} = 0")?.use { c ->
            while (c.moveToNext()) local.add(c.getLong(0))
        }
        val names = HashMap<Long, String>()
        val phones = HashMap<Long, MutableList<String>>()
        val emails = HashMap<Long, MutableList<String>>()
        for (chunk in local.chunked(400)) {
            val ids = chunk.joinToString(",")
            query(context, ContactsContract.Data.CONTENT_URI,
                arrayOf(ContactsContract.Data.RAW_CONTACT_ID, ContactsContract.Data.MIMETYPE, ContactsContract.Data.DATA1),
                "${ContactsContract.Data.RAW_CONTACT_ID} IN ($ids)")?.use { c ->
                while (c.moveToNext()) {
                    val id = c.getLong(0)
                    val value = c.getString(2) ?: continue
                    when (c.getString(1)) {
                        ContactsContract.CommonDataKinds.StructuredName.CONTENT_ITEM_TYPE -> names[id] = value
                        ContactsContract.CommonDataKinds.Phone.CONTENT_ITEM_TYPE -> phones.getOrPut(id) { ArrayList() }.add(value)
                        ContactsContract.CommonDataKinds.Email.CONTENT_ITEM_TYPE -> emails.getOrPut(id) { ArrayList() }.add(value)
                    }
                }
            }
        }
        return local.map { Triple(names[it] ?: "", phones[it] ?: emptyList<String>(), emails[it] ?: emptyList<String>()) }
    }

    // any contact's name by the key of each of its numbers, for naming a conversation
    private fun contactNames(context: Context): Map<String, String> {
        val out = HashMap<String, String>()
        query(context, ContactsContract.CommonDataKinds.Phone.CONTENT_URI,
            arrayOf(ContactsContract.CommonDataKinds.Phone.NUMBER, ContactsContract.CommonDataKinds.Phone.DISPLAY_NAME))?.use { c ->
            while (c.moveToNext()) {
                val number = c.getString(0) ?: continue
                val name = c.getString(1) ?: continue
                if (name.isNotBlank()) out.putIfAbsent(PhoneData.key(number), name)
            }
        }
        return out
    }

    // text messages, and the text of picture messages; a message of a kind that
    // cannot be read is skipped, the rest are kept
    private fun messages(context: Context): List<PhoneData.Sms> {
        val all = ArrayList<PhoneData.Sms>()
        query(context, Telephony.Sms.CONTENT_URI, arrayOf(Telephony.Sms.ADDRESS, Telephony.Sms.BODY, Telephony.Sms.DATE, Telephony.Sms.TYPE))?.use { c ->
            while (c.moveToNext()) {
                val body = c.getString(1) ?: continue
                // received is 1; sent, queued and failed are the person's own
                all.add(PhoneData.Sms(c.getString(0) ?: "", c.getInt(3) != Telephony.Sms.MESSAGE_TYPE_INBOX, body, c.getLong(2)))
            }
        }
        try {
            query(context, Telephony.Mms.CONTENT_URI, arrayOf(Telephony.Mms._ID, Telephony.Mms.DATE, Telephony.Mms.MESSAGE_BOX))?.use { c ->
                while (c.moveToNext()) {
                    val id = c.getLong(0)
                    val sent = c.getInt(2) != Telephony.Mms.MESSAGE_BOX_INBOX
                    val address = mmsAddress(context, id, sent) ?: continue
                    all.add(PhoneData.Sms(address, sent, mmsText(context, id), c.getLong(1) * 1000))
                }
            }
        } catch (e: Exception) {
            // pictures sent by this phone's carrier are not readable on every phone: texts are kept
        }
        return all
    }

    private fun mmsAddress(context: Context, id: Long, sent: Boolean): String? {
        val wanted = if (sent) 151 else 137 // PduHeaders.TO, FROM
        query(context, Uri.parse("content://mms/$id/addr"), arrayOf("address", "type"))?.use { c ->
            while (c.moveToNext()) if (c.getInt(1) == wanted) return c.getString(0)
        }
        return null
    }

    private fun mmsText(context: Context, id: Long): String {
        val text = StringBuilder()
        var other = false
        query(context, Uri.parse("content://mms/part"), arrayOf("ct", "text"), "mid = ?", arrayOf(id.toString()))?.use { c ->
            while (c.moveToNext()) {
                val type = c.getString(0) ?: ""
                if (type == "text/plain") c.getString(1)?.let { if (text.isNotEmpty()) text.append('\n'); text.append(it) }
                else if (!type.startsWith("application/smil")) other = true
            }
        }
        if (other) text.append(if (text.isEmpty()) "[picture or file]" else "\n[picture or file]")
        return text.toString()
    }

    private fun calls(context: Context): JSONArray {
        val out = JSONArray()
        query(context, CallLog.Calls.CONTENT_URI,
            arrayOf(CallLog.Calls.NUMBER, CallLog.Calls.CACHED_NAME, CallLog.Calls.TYPE, CallLog.Calls.DATE, CallLog.Calls.DURATION),
            order = "${CallLog.Calls.DATE} DESC")?.use { c ->
            while (c.moveToNext()) {
                val number = c.getString(0) ?: ""
                val name = c.getString(1)
                val kind = when (c.getInt(2)) {
                    CallLog.Calls.INCOMING_TYPE -> "Incoming"
                    CallLog.Calls.OUTGOING_TYPE -> "Outgoing"
                    CallLog.Calls.MISSED_TYPE -> "Missed"
                    CallLog.Calls.REJECTED_TYPE -> "Rejected"
                    CallLog.Calls.VOICEMAIL_TYPE -> "Voicemail"
                    CallLog.Calls.BLOCKED_TYPE -> "Blocked"
                    else -> "Call"
                }
                out.put(JSONObject().put("who", if (name.isNullOrBlank()) number.ifBlank { "Unknown" } else name)
                    .put("number", number).put("kind", kind).put("time", c.getLong(3) / 1000).put("secs", c.getLong(4)))
            }
        }
        return out
    }

    // the apps the person put on the phone; the system's own are not theirs to keep
    private fun apps(context: Context): JSONArray {
        val pm = context.packageManager
        val out = JSONArray()
        for (p in pm.getInstalledPackages(0)) {
            val info = p.applicationInfo ?: continue
            val system = info.flags and ApplicationInfo.FLAG_SYSTEM != 0 && info.flags and ApplicationInfo.FLAG_UPDATED_SYSTEM_APP == 0
            if (system) continue
            out.put(JSONObject().put("name", pm.getApplicationLabel(info).toString()).put("package", p.packageName).put("version", p.versionName ?: ""))
        }
        return out
    }
}
