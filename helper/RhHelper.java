import java.lang.reflect.Method;
import java.util.BitSet;

/**
 * Framework calls the panel daemon needs and the shell cannot make, run as root through app_process:
 * `CLASSPATH=/system/framework/rh-helper.jar app_process /system/bin RhHelper <action> [args]`.
 *
 *   state              hotspot state: 10 disabling, 11 disabled, 12 enabling, 13 enabled, 14 failed
 *   on | off           switch the hotspot (on keeps the saved SSID and password)
 *   config SSID PASS   save SSID and WPA2 password; restarts the hotspot when it is on
 *   ssid               the saved SSID
 *   subinfo            imei, imsi, iccid and phone number, one `key=value` per line
 *
 * Pure reflection: it builds without android.jar and reaches the hidden interfaces of Android 4.4.
 */
public class RhHelper {
    private static final int AP_ENABLED = 13;
    private static final int KEY_MGMT_WPA2_PSK = 4;

    public static void main(String[] args) throws Exception {
        String action = args.length > 0 ? args[0] : "state";

        if (action.equals("subinfo")) {
            Object info = service("iphonesubinfo", "com.android.internal.telephony.IPhoneSubInfo");
            print(info, "imei", "getDeviceId");
            print(info, "imsi", "getSubscriberId");
            print(info, "iccid", "getIccSerialNumber");
            print(info, "msisdn", "getLine1Number");
            return;
        }

        Object wifi = service("wifi", "android.net.wifi.IWifiManager");
        Class<?> iface = Class.forName("android.net.wifi.IWifiManager");
        Class<?> configClass = Class.forName("android.net.wifi.WifiConfiguration");
        Method setEnabled = iface.getMethod("setWifiApEnabled", configClass, boolean.class);
        int state = (Integer) iface.getMethod("getWifiApEnabledState").invoke(wifi);

        if (action.equals("state")) {
            System.out.println(state);
        } else if (action.equals("ssid")) {
            Object config = iface.getMethod("getWifiApConfiguration").invoke(wifi);
            System.out.println(config == null ? "" : configClass.getField("SSID").get(config));
        } else if (action.equals("on") || action.equals("off")) {
            setEnabled.invoke(wifi, null, action.equals("on"));
            System.out.println(action);
        } else if (action.equals("config") && args.length == 3) {
            Object config = configClass.newInstance();
            configClass.getField("SSID").set(config, args[1]);
            configClass.getField("preSharedKey").set(config, args[2]);
            BitSet keyMgmt = (BitSet) configClass.getField("allowedKeyManagement").get(config);
            keyMgmt.set(KEY_MGMT_WPA2_PSK);
            if (state == AP_ENABLED) {
                setEnabled.invoke(wifi, null, false);
                Thread.sleep(1500);
                setEnabled.invoke(wifi, config, true);
            } else {
                iface.getMethod("setWifiApConfiguration", configClass).invoke(wifi, config);
            }
            System.out.println("saved");
        } else {
            System.err.println("unknown action");
            System.exit(2);
        }
    }

    private static Object service(String name, String interfaceName) throws Exception {
        Object binder = Class.forName("android.os.ServiceManager")
                .getMethod("getService", String.class).invoke(null, name);
        return Class.forName(interfaceName + "$Stub")
                .getMethod("asInterface", Class.forName("android.os.IBinder")).invoke(null, binder);
    }

    private static void print(Object target, String key, String method) {
        String value = "";
        try {
            Object result = target.getClass().getMethod(method).invoke(target);
            value = result == null ? "" : result.toString();
        } catch (Exception ignored) {
            // A missing SIM makes some of these throw; the key stays empty.
        }
        System.out.println(key + "=" + value);
    }
}
