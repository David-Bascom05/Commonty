// A piece's sound without the silence the speech engine puts at its ends,
// a fifth of all the time it takes; 0.04 s of it stays at each. A pause inside
// it that is longer than `pauseMs` is cut to that. The sound is passed on as it
// comes: only silence that may be the end's is held back
package org.commonty.app

import kotlin.math.abs

internal class VoiceEnds(rate: Int, channels: Int, pauseMs: Int, private val play: (ByteArray, Int, Int) -> Unit) {
    private val frame = 2 * channels
    private val keep = rate / 25 * frame

    // what stays of a long pause on each side of the cut
    private val half = rate / 1000 * pauseMs / 2 * frame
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
        // from where it is to be played, and the end of the last that is loud
        var from = -1
        var end = 0
        for (at in 0 until size step frame) {
            if (!loud(all, at)) continue
            if (from < 0) {
                hold(all.copyOf(at))
                play(held, 0, minOf(held.size, half))
                play(held, maxOf(minOf(held.size, half), held.size - half), held.size)
                held.fill(0)
                held = ByteArray(0)
                begun = true
                from = at
            } else if (at - end > 2 * half) {
                play(all, from, end + half)
                from = at - half
            }
            end = at + frame
        }
        if (from >= 0) play(all, from, end)
        hold(all.copyOfRange(end, size))
        all.fill(0)
    }

    private fun loud(sound: ByteArray, at: Int) = (at until at + frame step 2).any {
        abs((sound[it + 1].toInt() shl 8) or (sound[it].toInt() and 0xff)) > QUIET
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
