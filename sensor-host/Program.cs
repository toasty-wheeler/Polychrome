// Polychrome's sensor and fan helper.
//
// Reads temperatures, fan speeds and fan controls through LibreHardwareMonitor
// and, when Polychrome asks, sets fan controls. It speaks newline-delimited
// JSON on 127.0.0.1:<port> to one client at a time:
//
//   helper -> Polychrome, about once a second:
//     {"admin":true,"hw":[{"id":"/lpc/nct6798d","name":"...","type":"SuperIO",
//       "parent":"/motherboard/...","sensors":[{"id":"...","name":"...",
//       "type":"Temperature|Fan|Control","value":41.5}]}]}
//   Polychrome -> helper, at least every few seconds:
//     {"set":{"/lpc/nct6798d/control/0":55.0, ...}}
//
// Safety: a control is only touched while it is in the latest "set" map.
// Controls that drop out of the map, and every touched control when the client
// goes quiet (6 s), disconnects or the helper exits, are handed back to the
// hardware's own (BIOS) control with SetDefault().
//
// USB controllers (pumps, fan hubs) are not opened at all: Polychrome drives
// some of those itself, and this helper must never send them commands.
//
// Usage: PolychromeSensors.exe [--port N] [--dump]

using System.Net;
using System.Net.Sockets;
using System.Security.Principal;
using System.Text;
using System.Text.Json;
using LibreHardwareMonitor.Hardware;

static class Program
{
    static readonly object Gate = new();
    static Computer? pc;
    static readonly Dictionary<string, ISensor> Controls = new();
    static readonly HashSet<string> Touched = new();

    static int Main(string[] args)
    {
        int port = 54240;
        bool dump = args.Contains("--dump");
        int pi = Array.IndexOf(args, "--port");
        if (pi >= 0 && pi + 1 < args.Length) int.TryParse(args[pi + 1], out port);

        pc = new Computer
        {
            IsCpuEnabled = true,
            IsGpuEnabled = true,
            IsMotherboardEnabled = true,
            IsStorageEnabled = true,
            IsMemoryEnabled = true,
            IsControllerEnabled = false,
            IsPsuEnabled = false,
            IsNetworkEnabled = false,
            IsBatteryEnabled = false,
        };
        pc.Open();
        AppDomain.CurrentDomain.ProcessExit += (_, _) => Shutdown();
        AppDomain.CurrentDomain.UnhandledException += (_, _) => Shutdown();
        Console.CancelKeyPress += (_, e) => { Shutdown(); };

        if (dump)
        {
            Update();
            Thread.Sleep(1000);
            Update();
            Console.WriteLine(Snapshot());
            Shutdown();
            return 0;
        }

        var listener = new TcpListener(IPAddress.Loopback, port);
        try { listener.Start(); }
        catch (SocketException) { Shutdown(); return 2; } // another copy is running
        var idleSince = DateTime.UtcNow;
        while (true)
        {
            if (!listener.Pending())
            {
                if ((DateTime.UtcNow - idleSince).TotalSeconds > 120) break; // Polychrome is gone
                Thread.Sleep(200);
                continue;
            }
            using (var client = listener.AcceptTcpClient())
            {
                try { Serve(client); } catch (Exception) { }
            }
            RestoreAll();
            idleSince = DateTime.UtcNow;
        }
        Shutdown();
        return 0;
    }

    static void Serve(TcpClient client)
    {
        client.NoDelay = true;
        var stream = client.GetStream();
        var lastSet = DateTime.UtcNow;
        var reader = new Thread(() =>
        {
            try
            {
                using var r = new StreamReader(stream, Encoding.UTF8, false, 4096, leaveOpen: true);
                string? line;
                while ((line = r.ReadLine()) != null)
                {
                    try { Apply(line); lastSet = DateTime.UtcNow; } catch (Exception) { }
                }
            }
            catch (Exception) { }
            try { client.Close(); } catch (Exception) { }
        }) { IsBackground = true };
        reader.Start();
        while (client.Connected && reader.IsAlive)
        {
            Update();
            if ((DateTime.UtcNow - lastSet).TotalSeconds > 6) RestoreAll();
            var bytes = Encoding.UTF8.GetBytes(Snapshot() + "\n");
            stream.Write(bytes, 0, bytes.Length);
            for (int i = 0; i < 10 && reader.IsAlive; i++) Thread.Sleep(100);
        }
    }

    static void Apply(string line)
    {
        using var doc = JsonDocument.Parse(line);
        if (!doc.RootElement.TryGetProperty("set", out var set) || set.ValueKind != JsonValueKind.Object) return;
        var want = new Dictionary<string, float>();
        foreach (var p in set.EnumerateObject())
        {
            if (p.Value.ValueKind == JsonValueKind.Number)
                want[p.Name] = Math.Max(0f, Math.Min(100f, (float)p.Value.GetDouble()));
        }
        lock (Gate)
        {
            foreach (var kv in want)
            {
                var (id, pct) = (kv.Key, kv.Value);
                if (!Controls.TryGetValue(id, out var s) || s.Control == null) continue;
                s.Control.SetSoftware(pct);
                Touched.Add(id);
            }
            foreach (var id in Touched.Where(t => !want.ContainsKey(t)).ToList())
            {
                if (Controls.TryGetValue(id, out var s)) s.Control?.SetDefault();
                Touched.Remove(id);
            }
        }
    }

    static void RestoreAll()
    {
        lock (Gate)
        {
            foreach (var id in Touched)
            {
                try { if (Controls.TryGetValue(id, out var s)) s.Control?.SetDefault(); } catch (Exception) { }
            }
            Touched.Clear();
        }
    }

    static int shutDown;
    static void Shutdown()
    {
        if (Interlocked.Exchange(ref shutDown, 1) != 0) return;
        RestoreAll();
        try { pc?.Close(); } catch (Exception) { }
    }

    static void Update()
    {
        lock (Gate)
        {
            foreach (var h in pc!.Hardware) UpdateTree(h);
        }
    }

    static void UpdateTree(IHardware h)
    {
        try { h.Update(); } catch (Exception) { }
        foreach (var s in h.SubHardware) UpdateTree(s);
    }

    static bool Wanted(SensorType t) => t is SensorType.Temperature or SensorType.Fan or SensorType.Control;

    // CPU and GPU load, power and clocks, for number displays (DeepCool
    // digital coolers and cases) and live-readings screens.
    static bool WantedStat(IHardware h, SensorType t) =>
        (h.HardwareType is HardwareType.Cpu or HardwareType.GpuNvidia or HardwareType.GpuAmd or HardwareType.GpuIntel)
        && t is SensorType.Load or SensorType.Power or SensorType.Clock;

    static string Snapshot()
    {
        var hw = new List<object>();
        lock (Gate)
        {
            foreach (var h in pc!.Hardware) Collect(h, null, hw);
        }
        bool admin = new WindowsPrincipal(WindowsIdentity.GetCurrent()).IsInRole(WindowsBuiltInRole.Administrator);
        return JsonSerializer.Serialize(new { admin, hw });
    }

    static void Collect(IHardware h, string? parent, List<object> outList)
    {
        var sensors = new List<object>();
        foreach (var s in h.Sensors)
        {
            if (!Wanted(s.SensorType) && !WantedStat(h, s.SensorType)) continue;
            if (s.SensorType == SensorType.Control) Controls[s.Identifier.ToString()] = s;
            float? v = s.Value;
            if (v.HasValue && (float.IsNaN(v.Value) || float.IsInfinity(v.Value))) v = null;
            sensors.Add(new
            {
                id = s.Identifier.ToString(),
                name = s.Name,
                type = s.SensorType.ToString(),
                value = v,
            });
        }
        outList.Add(new
        {
            id = h.Identifier.ToString(),
            name = h.Name,
            type = h.HardwareType.ToString(),
            parent,
            sensors,
        });
        foreach (var sub in h.SubHardware) Collect(sub, h.Identifier.ToString(), outList);
    }
}
