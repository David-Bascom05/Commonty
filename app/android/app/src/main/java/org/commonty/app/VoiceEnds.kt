// A piece's sound without the silence the speech engine puts at its ends,
// a fifth of all the time it takes; 0.04 s of it stays at each. The sound is
// passed on as it comes: only silence that may be the end's is held back
package org.commonty.app

import kotlin.math.abs

internal class VoiceEnds(rate: Int, channels: Int, private val play: (ByteArray, Int, Int) -> Unit) {
    private val frame = 2 * channels
    private val keep = rate / 25 * frame
    private var begun = false

    // silence that may be the end's, and at first the last of the beginning's
    private var held = ByteArray(0)

    // a frame cut in two
    private var part = ByteArray(0)

    // 16-bit sound, low byte first
    fun take(sound: ByteArray) {
        val all = part + sound
        val size = all.size - all.size % frame
        part = all.copyOfRange(size, all.size)
        var first = -1
        var last = -1
        for (i in 0 until size step 2) {
            if (abs((all[i + 1].toInt() shl 8) or (all[i].toInt() and 0xff)) > QUIET) {
                if (first < 0) first = i
                last = i
            }
        }
        if (first < 0) {
            hold(all.copyOf(size))
        } else {
            hold(all.copyOf(first - first % frame))
            begun = true
            play(held, 0, held.size)
            held.fill(0)
            held = ByteArray(0)
            val end = last - last % frame + frame
            play(all, first - first % frame, end)
            hold(all.copyOfRange(end, size))
        }
        all.fill(0)
    }

    private fun hold(more: ByteArray) {
        val both = held + more
        held = if (begun) both else both.copyOfRange(maxOf(0, both.size - keep), both.size)
    }

    fun end() {
        if (begun) play(held, 0, minOf(keep, held.size))
        held = ByteArray(0)
    }

    private companion object {
        // of 32767: under it nobody hears a voice
        const val QUIET = 150
    }
}
