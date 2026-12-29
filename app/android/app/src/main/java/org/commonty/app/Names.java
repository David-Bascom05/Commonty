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
import android.util.Log;
import java.io.IOException;
import java.net.DatagramPacket;
import java.net.DatagramSocket;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.util.Arrays;
import java.util.LinkedHashSet;
import java.util.Set;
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
    // the networks beside every VPN that lead to the internet
    private static final Set<Network> there = new LinkedHashSet<>();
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

    /** The network the phone is on beside the VPN: one that works, and of those one that costs nothing */
    public static Network beside(ConnectivityManager m) {
        Network[] all;
        synchronized (there) {
            if (!watches) {
                watches = true;
                watch(m);
            }
            // told of them only a moment later
            for (long end = System.nanoTime() + 2_000_000_000L; there.isEmpty() && System.nanoTime() < end; ) {
                try {
                    there.wait(100);
                } catch (InterruptedException e) {
                    Thread.currentThread().interrupt();
                    return null;
                }
            }
            all = there.toArray(new Network[0]);
        }
        Network best = null;
        int most = -1;
        for (Network n : all) {
            NetworkCapabilities c = m.getNetworkCapabilities(n);
            if (c == null) continue;
            int good = (c.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED) ? 2 : 0) + (c.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED) ? 1 : 0);
            if (good > most) {
                best = n;
                most = good;
            }
        }
        return best;
    }

    private static void watch(ConnectivityManager m) {
        NetworkRequest wanted = new NetworkRequest.Builder().addCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET).addCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN).build();
        m.registerNetworkCallback(wanted, new ConnectivityManager.NetworkCallback() {
            @Override
            public void onAvailable(Network n) {
                synchronized (there) {
                    there.add(n);
                    there.notifyAll();
                }
            }

            @Override
            public void onLost(Network n) {
                synchronized (there) {
                    there.remove(n);
                }
            }
        });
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

    // Android 9 has no such call: its name servers one after another. With a
    // "Private DNS" provider set it asks that one itself, and us only where it is
    private static byte[] byHand(ConnectivityManager m, Network on, byte[] question) throws IOException {
        LinkProperties p = m.getLinkProperties(on);
        if (p == null) return null;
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
}
