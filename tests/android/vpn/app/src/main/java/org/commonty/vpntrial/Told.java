package org.commonty.vpntrial;

import android.app.admin.DevicePolicyManager;
import android.content.BroadcastReceiver;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import java.net.DatagramPacket;
import java.net.DatagramSocket;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.Socket;
import java.nio.charset.StandardCharsets;

// What the test asks for through adb; the answer is the broadcast's data.
// Net runs in the VPN's own process, App in the app's
public abstract class Told extends BroadcastReceiver {
    public static class Net extends Told {}

    public static class App extends Told {}

    @Override
    public void onReceive(Context context, Intent intent) {
        PendingResult result = goAsync();
        new Thread(() -> {
            String said;
            try {
                said = does(context, intent.getStringExtra("do"), intent.getStringExtra("with"));
            } catch (Exception e) {
                said = "no: " + e;
            }
            result.setResultData(said.replace('"', '\'').replace('\n', ' '));
            result.finish();
        }).start();
    }

    private static String does(Context context, String what, String with) throws Exception {
        switch (what) {
            // one interface as asked: org.commonty.vpntrial.Net, make
            case "make": {
                org.commonty.vpntrial.Net.keep(context, with);
                org.commonty.vpntrial.Net.made.clear();
                context.startForegroundService(new Intent(context, org.commonty.vpntrial.Net.class));
                String said = org.commonty.vpntrial.Net.made.poll(8, java.util.concurrent.TimeUnit.SECONDS);
                return said == null ? "no: never made" : said;
            }
            case "state":
                return org.commonty.vpntrial.Net.state();
            // a question passed on for a name that nobody but this asks for:
            // where it is asked again at our own name server, it came back
            case "passes": {
                byte[] a = org.commonty.app.Names.ask(context, question(with));
                Thread.sleep(500);
                boolean found = a != null && (a[3] & 15) == 0 && a[7] > 0;
                return (found ? "found" : "not found") + ", came back " + org.commonty.vpntrial.Net.asked.getOrDefault(with + ".", 0);
            }
            // the same asked in the open, as Names.java did on Android 9 until it
            // was mended: so the test is seen to notice it
            case "open": {
                android.net.ConnectivityManager m = context.getSystemService(android.net.ConnectivityManager.class);
                android.net.Network on = org.commonty.app.Names.beside(m);
                byte[] q = question(with);
                for (InetAddress to : m.getLinkProperties(on).getDnsServers()) {
                    try (DatagramSocket s = new DatagramSocket()) {
                        on.bindSocket(s);
                        s.send(new DatagramPacket(q, q.length, to, 53));
                    }
                }
                return "sent";
            }
            // each network's interface and its name servers
            case "servers": {
                android.net.ConnectivityManager m = context.getSystemService(android.net.ConnectivityManager.class);
                StringBuilder all = new StringBuilder();
                for (android.net.Network n : m.getAllNetworks()) {
                    android.net.LinkProperties p = m.getLinkProperties(n);
                    if (p == null) continue;
                    for (InetAddress s : p.getDnsServers()) all.append(p.getInterfaceName()).append('=').append(s.getHostAddress()).append(' ');
                }
                return all.toString();
            }
            case "name":
                return InetAddress.getByName(with).getHostAddress();
            // <address or name>:<port>:<what is sent>
            case "udp":
            case "tcp": {
                String[] w = with.split(":", 3);
                return what.equals("udp") ? udp(w[0], Integer.parseInt(w[1]), w[2]) : tcp(w[0], Integer.parseInt(w[1]), w[2]);
            }
            // many, one after another and each from a new socket, for as long as told
            case "stream": {
                String[] w = with.split(":");
                long end = System.nanoTime() + Long.parseLong(w[3]) * 1_000_000_000L;
                int sent = 0;
                InetAddress to = InetAddress.getByName(w[0]);
                while (System.nanoTime() < end) {
                    byte[] b = (w[2] + "-" + sent).getBytes(StandardCharsets.UTF_8);
                    try (DatagramSocket s = new DatagramSocket()) {
                        s.send(new DatagramPacket(b, b.length, to, Integer.parseInt(w[1])));
                        sent++;
                    } catch (java.io.IOException e) {
                        // nothing leaves
                    }
                    Thread.sleep(3);
                }
                return "sent " + sent;
            }
            // Android's two settings, off with an empty word
            case "always": {
                DevicePolicyManager m = context.getSystemService(DevicePolicyManager.class);
                m.setAlwaysOnVpnPackage(new ComponentName(context, Admin.class), with.equals("off") ? null : context.getPackageName(), with.equals("block"));
                return "yes";
            }
            default:
                return "no: " + what;
        }
    }

    // for the IPv4 address of a name
    private static byte[] question(String name) throws java.io.IOException {
        java.io.ByteArrayOutputStream q = new java.io.ByteArrayOutputStream();
        q.write(new byte[] {7, 7, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0});
        for (String l : name.split("[.]")) {
            q.write(l.length());
            q.write(l.getBytes(StandardCharsets.UTF_8));
        }
        q.write(new byte[] {0, 0, 1, 0, 1});
        return q.toByteArray();
    }

    static String udp(String to, int port, String word) throws java.io.IOException {
        try (DatagramSocket s = new DatagramSocket()) {
            s.setSoTimeout(3000);
            byte[] b = word.getBytes(StandardCharsets.UTF_8);
            s.send(new DatagramPacket(b, b.length, InetAddress.getByName(to), port));
            DatagramPacket p = new DatagramPacket(new byte[500], 500);
            s.receive(p);
            return new String(p.getData(), 0, p.getLength(), StandardCharsets.UTF_8);
        }
    }

    static String tcp(String to, int port, String word) throws java.io.IOException {
        try (Socket s = new Socket()) {
            s.connect(new InetSocketAddress(InetAddress.getByName(to), port), 4000);
            s.setSoTimeout(4000);
            s.getOutputStream().write((word + "\r\n\r\n").getBytes(StandardCharsets.UTF_8));
            byte[] b = new byte[500];
            int n = s.getInputStream().read(b);
            return n < 0 ? "no: closed" : new String(b, 0, n, StandardCharsets.UTF_8);
        }
    }
}
