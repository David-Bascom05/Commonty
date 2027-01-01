package org.commonty.app;

import android.content.Context;
import android.net.ConnectivityManager;
import android.net.DnsResolver;
import android.net.LinkProperties;
import android.net.Network;
import android.net.NetworkCapabilities;
import android.net.NetworkRequest;
import android.os.Build;
import android.os.CancellationSignal;
import android.os.Handler;
import android.os.HandlerThread;
import android.util.Log;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.net.DatagramPacket;
import java.net.DatagramSocket;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.TimeUnit;

// Names while the VPN is ours (Vpn.kt). Android then asks our name server for
// every name; what is not under `.internal` is asked here as the phone would
// have asked without us: on the Wi-Fi or by the carrier it is on now, at the
// name servers it got there, encrypted where the person has set "Private DNS".
// Never anywhere else: with no such network there is no answer. In Java, as
// the emulator test's app is built with this very file (tests/android/vpn).
public final class Names {
    private static final long MOST_MS = 8000;
    private static final Object LOCK = new Object();
    private static Network under;
    private static boolean watches;

    private Names() {}

    /** The answer to a question as it came, or null. It waits, 8 seconds at most */
    public static byte[] ask(Context context, byte[] question) {
        ConnectivityManager m = context.getSystemService(ConnectivityManager.class);
        Network on = beside(m);
        if (on == null) return null;
        try {
            return Build.VERSION.SDK_INT >= 29 ? bySystem(on, question) : byHand(m, on, question);
        } catch (Exception e) {
            // which name it was is nobody's to read
            Log.w("Commonty", "network: a name was not answered: " + e.getClass().getSimpleName());
            return null;
        }
    }

    /** The network the phone is on beside the VPN, as Android itself chooses it: a Wi-Fi before the carrier's, also one that costs */
    public static Network beside(ConnectivityManager m) {
        synchronized (LOCK) {
            if (!watches) {
                watch(m);
                watches = true;
            }
            // told of it only a moment later
            for (long end = System.nanoTime() + 2_000_000_000L; under == null && System.nanoTime() < end; ) {
                try {
                    LOCK.wait(100);
                } catch (InterruptedException e) {
                    Thread.currentThread().interrupt();
                    return null;
                }
            }
            return under;
        }
    }

    // while the VPN is ours it is what Android calls our default network, so it
    // is asked for the best of those that are no VPN, which it ranks as its own default
    private static void watch(ConnectivityManager m) {
        NetworkRequest wanted = new NetworkRequest.Builder().addCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET).addCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN).build();
        ConnectivityManager.NetworkCallback told = new ConnectivityManager.NetworkCallback() {
            @Override
            public void onAvailable(Network n) {
                synchronized (LOCK) {
                    under = n;
                    LOCK.notifyAll();
                }
            }

            @Override
            public void onLost(Network n) {
                synchronized (LOCK) {
                    if (n.equals(under)) under = null;
                }
            }
        };
        HandlerThread t = new HandlerThread("names");
        t.start();
        Handler on = new Handler(t.getLooper());
        if (Build.VERSION.SDK_INT >= 31) m.registerBestMatchingNetworkCallback(wanted, told, on);
        // before that only one who requests a network is told of the best alone;
        // the one there is satisfies it, so nothing is switched on for it
        else m.requestNetwork(wanted, told, on);
    }

    private static byte[] bySystem(Network on, byte[] question) throws Exception {
        CompletableFuture<byte[]> said = new CompletableFuture<>();
        CancellationSignal enough = new CancellationSignal();
        DnsResolver.getInstance().rawQuery(on, question, DnsResolver.FLAG_EMPTY, Runnable::run, enough, new DnsResolver.Callback<byte[]>() {
            @Override
            public void onAnswer(byte[] answer, int code) {
                said.complete(answer);
            }

            @Override
            public void onError(DnsResolver.DnsException e) {
                said.completeExceptionally(e);
            }
        });
        try {
            return said.get(MOST_MS, TimeUnit.MILLISECONDS);
        } finally {
            enough.cancel();
        }
    }

    // Android 9 has no such call: its name servers one after another. But where it
    // asks them encrypted, that is the system's to do, which looks up addresses
    // alone: then nothing else is asked, and never in the open
    private static byte[] byHand(ConnectivityManager m, Network on, byte[] question) throws Exception {
        LinkProperties p = m.getLinkProperties(on);
        if (p == null) return null;
        if (p.isPrivateDnsActive()) return addresses(on, question);
        long end = System.nanoTime() + MOST_MS * 1_000_000;
        for (InetAddress at : p.getDnsServers()) {
            long left = (end - System.nanoTime()) / 1_000_000;
            if (left <= 0) break;
            try (DatagramSocket s = new DatagramSocket()) {
                on.bindSocket(s);
                // from that server alone
                s.connect(new InetSocketAddress(at, 53));
                s.setSoTimeout((int) Math.min(left, 3000));
                s.send(new DatagramPacket(question, question.length));
                DatagramPacket a = new DatagramPacket(new byte[8192], 8192);
                s.receive(a);
                if (a.getLength() >= 12 && a.getData()[0] == question[0] && a.getData()[1] == question[1]) return Arrays.copyOf(a.getData(), a.getLength());
            } catch (IOException e) {
                // the next one
            }
        }
        return null;
    }

    private static byte[] addresses(Network on, byte[] question) throws Exception {
        StringBuilder name = new StringBuilder();
        int i = 12;
        for (; question[i] != 0; i += 1 + question[i]) name.append(new String(question, i + 1, question[i], StandardCharsets.ISO_8859_1)).append('.');
        int end = i + 5, kind = (question[i + 1] & 255) << 8 | question[i + 2] & 255;
        if (kind != 1 && kind != 28 || name.length() == 0) return null;
        CompletableFuture<InetAddress[]> said = new CompletableFuture<>();
        // it cannot be told to stop, and ends by itself
        new Thread(() -> {
            try {
                said.complete(on.getAllByName(name.substring(0, name.length() - 1)));
            } catch (Exception e) {
                said.completeExceptionally(e);
            }
        }).start();
        ByteArrayOutputStream records = new ByteArrayOutputStream();
        int n = 0;
        for (InetAddress at : said.get(MOST_MS, TimeUnit.MILLISECONDS)) {
            byte[] a = at.getAddress();
            if (a.length != (kind == 1 ? 4 : 16) || n == 100) continue;
            // the question's name, the kind, for a minute
            records.write(new byte[] {(byte) 0xc0, 12, 0, (byte) kind, 0, 1, 0, 0, 0, 60, 0, (byte) a.length});
            records.write(a);
            n++;
        }
        byte[] answer = Arrays.copyOf(question, end + records.size());
        answer[2] = (byte) (0x80 | question[2] & 1);
        answer[3] = (byte) 0x80;
        Arrays.fill(answer, 6, 12, (byte) 0);
        answer[7] = (byte) n;
        System.arraycopy(records.toByteArray(), 0, answer, end, records.size());
        return answer;
    }
}
