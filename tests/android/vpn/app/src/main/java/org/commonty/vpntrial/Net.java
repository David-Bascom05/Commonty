package org.commonty.vpntrial;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.content.Context;
import android.content.Intent;
import android.net.ConnectivityManager;
import android.net.Network;
import android.net.NetworkCapabilities;
import android.net.NetworkRequest;
import android.net.VpnService;
import android.os.Build;
import android.os.Handler;
import android.os.HandlerThread;
import android.os.ParcelFileDescriptor;
import android.util.Log;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.net.DatagramPacket;
import java.net.DatagramSocket;
import java.net.InetAddress;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Arrays;
import java.util.Map;
import java.util.concurrent.ArrayBlockingQueue;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.atomic.AtomicInteger;

// A VPN with the interface Vpn.kt makes: a person's own networks' addresses,
// their name server, and the search domain. It is told in one line what else:
//   names=ours   our name server refuses what is not .internal, as core/network/src/dns.rs
//   names=pass   and asks the others elsewhere: the box with `all`, else the phone's network
//   names=none   no name server of ours is given
//   all=1        everything goes to the box (tests/android/vpn.py), not the own networks alone
//   bound=1      this process is bound to the phone's own network, so as not to
//                go into its own VPN
public class Net extends VpnService {
    static final String TAG = "trial";
    static final String BOX = "81.2.69.142";
    static final int PORT = 7482;
    private static final String DNS = "fd63:6f6d:6d01::53";
    static final ArrayBlockingQueue<String> made = new ArrayBlockingQueue<>(1);

    private static volatile Net here;
    private static volatile Network under;
    private static volatile String how = "";
    private static volatile DatagramSocket box;
    private static final AtomicInteger looped = new AtomicInteger();
    // a question sent on, by its number: the packet it came in
    private static final Map<Integer, byte[]> waits = new ConcurrentHashMap<>();
    // the names our name server was asked for, and how often each
    static final Map<String, Integer> asked = new ConcurrentHashMap<>();
    private volatile ParcelFileDescriptor tun;

    static void keep(Context c, String with) throws IOException {
        Files.write(told(c), with.getBytes(StandardCharsets.UTF_8));
    }

    static Path told(Context c) {
        return c.getFilesDir().toPath().resolve("told");
    }

    private static boolean is(String what) {
        return Arrays.asList(how.split(" ")).contains(what);
    }

    static String state() {
        Net n = here;
        return n == null ? "no service" : (Build.VERSION.SDK_INT < 29 ? "" : "always on " + n.isAlwaysOn() + ", blocks " + n.isLockdownEnabled() + ", ") + "under " + under + ", came back in " + looped.get();
    }

    @Override
    public void onCreate() {
        super.onCreate();
        here = this;
        NotificationManager m = getSystemService(NotificationManager.class);
        m.createNotificationChannel(new NotificationChannel("trial", "Trial", NotificationManager.IMPORTANCE_MIN));
        startForeground(1, new Notification.Builder(this, "trial").setSmallIcon(android.R.drawable.ic_dialog_info).setContentTitle("Trial").build());
        HandlerThread t = new HandlerThread("networks");
        t.start();
        // the best there is that is no VPN, and each that takes its place
        NetworkRequest beside = new NetworkRequest.Builder().addCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN).addCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET).build();
        ConnectivityManager m2 = getSystemService(ConnectivityManager.class);
        ConnectivityManager.NetworkCallback told = new ConnectivityManager.NetworkCallback() {
            @Override
            public void onAvailable(Network n) {
                under = n;
                Log.i(TAG, "under " + n);
                binds();
            }

            @Override
            public void onLost(Network n) {
                if (n.equals(under)) under = null;
                Log.i(TAG, "lost " + n);
            }
        };
        if (Build.VERSION.SDK_INT >= 31) m2.registerBestMatchingNetworkCallback(beside, told, new Handler(t.getLooper()));
        else m2.requestNetwork(beside, told, new Handler(t.getLooper()));
    }

    // Android starts it with nothing after a restart: then as last told
    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        try {
            how = new String(Files.readAllBytes(told(this)), StandardCharsets.UTF_8);
        } catch (IOException e) {
            how = "names=ours";
        }
        new Thread(() -> {
            String said;
            try {
                said = make();
            } catch (Exception e) {
                said = "no: " + e;
            }
            Log.i(TAG, "made: " + how + ": " + said);
            made.offer(said);
        }).start();
        return START_STICKY;
    }

    private synchronized String make() throws Exception {
        // as Vpn.kt: only then is this app the phone's VPN
        if (prepare(this) != null) return "no: not allowed";
        for (int i = 0; under == null && i < 50; i++) Thread.sleep(100);
        Builder b = new Builder().setSession("Trial").setMtu(1280).setBlocking(true)
            .addAddress("fd63:6f6d:6d01::7", 128).addAddress("100.77.0.7", 32)
            .addRoute("fd63:6f6d:6d01::", 48).addRoute("100.77.0.0", 16)
            .addSearchDomain("internal");
        if (!is("names=none")) b.addDnsServer(DNS);
        if (is("all=1")) b.addRoute("0.0.0.0", 0).addRoute("::", 0);
        binds();
        ParcelFileDescriptor now = b.establish();
        if (now == null) return "no: not made";
        ParcelFileDescriptor old = tun;
        tun = now;
        new Thread(() -> carries(now)).start();
        if (old != null) old.close();
        return "yes";
    }

    // the sockets of before belong to a network that may be gone
    private void binds() {
        ConnectivityManager m = getSystemService(ConnectivityManager.class);
        boolean yes = m.bindProcessToNetwork(is("bound=1") ? under : null);
        try {
            DatagramSocket s = new DatagramSocket();
            DatagramSocket old = box;
            box = s;
            if (old != null) old.close();
            new Thread(() -> hears(s)).start();
        } catch (IOException e) {
            yes = false;
        }
        Log.i(TAG, "bound: " + is("bound=1") + " " + yes);
    }

    private void carries(ParcelFileDescriptor on) {
        byte[] b = new byte[2000];
        try (FileInputStream in = new FileInputStream(on.getFileDescriptor())) {
            for (int n; (n = in.read(b)) >= 0; ) {
                if (n < 20) continue;
                byte[] p = Arrays.copyOf(b, n);
                try {
                    one(p);
                } catch (IOException | RuntimeException e) {
                    // that packet is lost, as on any network
                }
            }
        } catch (IOException e) {
            // closed: another took its place
        }
    }

    private void one(byte[] p) throws IOException {
        boolean six = (p[0] & 0xf0) == 0x60;
        if (six && p[6] == 17 && at(p, 42) == 53 && Arrays.equals(Arrays.copyOfRange(p, 24, 40), InetAddress.getByName(DNS).getAddress())) {
            named(p);
        } else if (!six && Arrays.equals(Arrays.copyOfRange(p, 16, 20), InetAddress.getByName(BOX).getAddress())) {
            // our own, which was to go beside
            looped.incrementAndGet();
        } else if (is("all=1")) {
            box.send(new DatagramPacket(p, p.length, InetAddress.getByName(BOX), PORT));
        }
    }

    private void named(byte[] p) throws IOException {
        byte[] q = Arrays.copyOfRange(p, 48, p.length);
        StringBuilder name = new StringBuilder();
        int i = 12;
        for (; q[i] != 0; i += 1 + q[i]) name.append(new String(q, i + 1, q[i], StandardCharsets.UTF_8)).append('.');
        int end = i + 5, type = at(q, i + 1);
        asked.merge(name.toString(), 1, Integer::sum);
        boolean ours = name.toString().endsWith("internal."), known = name.toString().equals("desk.internal.");
        if (ours || is("names=ours")) {
            boolean here = known && type == 1;
            byte[] a = Arrays.copyOf(Arrays.copyOf(q, end), end + (here ? 16 : 0));
            a[2] = (byte) (0x84 | (q[2] & 1));
            a[3] = (byte) (0x80 | (known ? 0 : ours ? 3 : 5));
            Arrays.fill(a, 6, 12, (byte) 0);
            if (here) {
                a[7] = 1;
                System.arraycopy(new byte[] {(byte) 0xc0, 12, 0, 1, 0, 1, 0, 0, 0, 1, 0, 4, 100, 77, 0, 9}, 0, a, end, 16);
            }
            answers(p, a);
            return;
        }
        if (is("all=1")) {
            waits.put(at(q, 0), p);
            byte[] d = new byte[q.length + 1];
            d[0] = 'D';
            System.arraycopy(q, 0, d, 1, q.length);
            box.send(new DatagramPacket(d, d.length, InetAddress.getByName(BOX), PORT));
        } else {
            // the app's own code
            new Thread(() -> {
                byte[] a = org.commonty.app.Names.ask(this, q);
                try {
                    if (a != null) {
                        System.arraycopy(q, 0, a, 0, 2);
                        answers(p, a);
                    }
                } catch (IOException e) {
                    // the interface was made anew
                }
            }).start();
        }
    }

    private void hears(DatagramSocket s) {
        byte[] b = new byte[2000];
        try {
            while (true) {
                DatagramPacket d = new DatagramPacket(b, b.length);
                s.receive(d);
                byte[] p = Arrays.copyOf(b, d.getLength());
                if (p[0] == 'D') {
                    byte[] a = Arrays.copyOfRange(p, 1, p.length);
                    byte[] asked = waits.remove(at(a, 0));
                    if (asked != null) answers(asked, a);
                } else if ((p[0] & 0xf0) == 0x40 || (p[0] & 0xf0) == 0x60) {
                    gives(p);
                }
            }
        } catch (IOException e) {
            // its place was taken
        }
    }

    // the answer `a` to the question that came in the packet `asked`
    private void answers(byte[] asked, byte[] a) throws IOException {
        byte[] p = new byte[48 + a.length];
        p[0] = 0x60;
        put(p, 4, 8 + a.length);
        p[6] = 17;
        p[7] = 64;
        System.arraycopy(asked, 24, p, 8, 16);
        System.arraycopy(asked, 8, p, 24, 16);
        put(p, 40, 53);
        put(p, 42, at(asked, 40));
        put(p, 44, 8 + a.length);
        System.arraycopy(a, 0, p, 48, a.length);
        long sum = 17 + 8 + a.length;
        for (int i = 8; i < p.length; i += 2) sum += (p[i] & 255) << 8 | (i + 1 < p.length ? p[i + 1] & 255 : 0);
        while (sum > 0xffff) sum = (sum & 0xffff) + (sum >> 16);
        put(p, 46, sum == 0xffff ? 0xffff : (int) (~sum & 0xffff));
        gives(p);
    }

    private void gives(byte[] p) throws IOException {
        // not closed: the interface's own descriptor
        new FileOutputStream(tun.getFileDescriptor()).write(p);
    }

    private static int at(byte[] b, int i) {
        return (b[i] & 255) << 8 | b[i + 1] & 255;
    }

    private static void put(byte[] b, int i, int v) {
        b[i] = (byte) (v >> 8);
        b[i + 1] = (byte) v;
    }

    @Override
    public void onRevoke() {
        Log.i(TAG, "revoked");
    }

    @Override
    public void onDestroy() {
        here = null;
        super.onDestroy();
    }
}
