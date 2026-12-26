// Prova controllata delle luci RAM (controller ENE) attraverso PawnIO.
// Compilato da prova-ram.ps1 con il compilatore di Windows PowerShell (C# 5).
//
// Regole fisse, applicate in Guardia:
// - nessuna scrittura agli indirizzi 0x50-0x57, dove stanno i dati di configurazione dei moduli
// - a 0x36 e 0x37 solo il comando standard che sceglie quale meta' dei dati leggere
// - ai controller ENE solo i registri elencati, mai il salvataggio permanente (0xAA)
// - al primo comportamento inatteso ci si ferma
using System;
using System.Collections.Generic;
using System.IO;
using System.Runtime.InteropServices;
using System.Security.AccessControl;
using System.Security.Principal;
using System.Text;
using System.Threading;

namespace ProvaRam
{
    public class Fermo : Exception { public Fermo(string m) : base(m) { } }

    public interface IBus
    {
        // Restituisce 0 se riuscito. tipo: 1 byte, 2 byte con comando, 3 word con comando.
        int Xfer(int addr, bool lettura, int comando, int tipo, int dato, out int letto);
        void Blocca();
        void Libera();
    }

    public class PawnBus : IBus, IDisposable
    {
        const string DLL = @"C:\Program Files\PawnIO\PawnIOLib.dll";
        [DllImport(DLL)] static extern int pawnio_open(out IntPtr h);
        [DllImport(DLL)] static extern int pawnio_load(IntPtr h, byte[] blob, UIntPtr size);
        [DllImport(DLL, CharSet = CharSet.Ansi)]
        static extern int pawnio_execute(IntPtr h, string nome, ulong[] i, UIntPtr ni, ulong[] o, UIntPtr no, out UIntPtr usati);
        [DllImport(DLL)] static extern int pawnio_close(IntPtr h);

        IntPtr h;
        readonly Mutex mutex;

        public PawnBus(string modulo)
        {
            var regole = new MutexSecurity();
            regole.AddAccessRule(new MutexAccessRule(new SecurityIdentifier(WellKnownSidType.WorldSid, null),
                MutexRights.Synchronize | MutexRights.Modify, AccessControlType.Allow));
            bool nuovo;
            try { mutex = new Mutex(false, @"Global\Access_SMBUS.HTP.Method", out nuovo, regole); }
            catch (UnauthorizedAccessException)
            {
                mutex = Mutex.OpenExisting(@"Global\Access_SMBUS.HTP.Method", MutexRights.Synchronize | MutexRights.Modify);
            }
            int r = pawnio_open(out h);
            if (r != 0) throw new Fermo("PawnIO non si apre: 0x" + r.ToString("X8"));
            byte[] b = File.ReadAllBytes(modulo);
            r = pawnio_load(h, b, (UIntPtr)(ulong)b.Length);
            if (r != 0) { pawnio_close(h); throw new Fermo("Modulo SMBus rifiutato: 0x" + r.ToString("X8")); }
            // Nessuna scelta di porta: deve essere gia' attiva la 0, quella delle memorie.
            ulong porta;
            Blocca();
            try { porta = Esegui("ioctl_piix4_port_sel", new ulong[] { ulong.MaxValue }, 1)[0]; }
            finally { Libera(); }
            if (porta != 0) { Dispose(); throw new Fermo("Porta SMBus attiva diversa da 0: " + porta); }
        }

        ulong[] Esegui(string nome, ulong[] i, int no)
        {
            var o = new ulong[no];
            UIntPtr u;
            int r = pawnio_execute(h, nome, i, (UIntPtr)(ulong)i.Length, o, (UIntPtr)(ulong)no, out u);
            if (r != 0) throw new Fermo(nome + ": 0x" + r.ToString("X8"));
            return o;
        }

        public int Xfer(int addr, bool lettura, int comando, int tipo, int dato, out int letto)
        {
            var i = new ulong[] { (ulong)addr, lettura ? 1UL : 0UL, (ulong)comando, (ulong)tipo, (ulong)dato, 0, 0, 0, 0 };
            var o = new ulong[5];
            UIntPtr u;
            int r = pawnio_execute(h, "ioctl_smbus_xfer", i, (UIntPtr)9u, o, (UIntPtr)5u, out u);
            letto = (int)(o[0] & 0xFFFF);
            return r;
        }

        public void Blocca()
        {
            try { if (!mutex.WaitOne(5000)) throw new Fermo("SMBus occupato da un altro programma"); }
            catch (AbandonedMutexException) { }
        }
        public void Libera() { mutex.ReleaseMutex(); }
        public void Dispose() { if (h != IntPtr.Zero) { pawnio_close(h); h = IntPtr.Zero; } }
    }

    // Unico punto da cui passano le operazioni: qui si decide cosa e' permesso.
    public class Guardia
    {
        readonly IBus bus;
        readonly HashSet<int> ene = new HashSet<int>();
        public Guardia(IBus b) { bus = b; }

        public static readonly int[] Indirizzi =
            { 0x77, 0x70, 0x71, 0x72, 0x73, 0x74, 0x75, 0x76, 0x4F, 0x66, 0x67, 0x39, 0x3A, 0x3B, 0x3C, 0x3D };

        public void Blocca() { bus.Blocca(); }
        public void Libera() { bus.Libera(); }

        int Leggi(int addr, int cmd, int tipo, out int v)
        {
            int r = bus.Xfer(addr, true, cmd, tipo, 0, out v);
            v &= 0xFF;
            return r;
        }

        public bool Risponde(int addr, out int errore)
        {
            int v;
            errore = Leggi(addr, 0, 1, out v);
            return errore == 0;
        }

        public int LeggiByte(int addr, int cmd)
        {
            int v = 0, r = 0;
            for (int n = 0; n < 3; n++)
            {
                r = Leggi(addr, cmd, 2, out v);
                if (r == 0) return v;
                Thread.Sleep(5);
            }
            throw new Fermo(string.Format("Lettura non riuscita a 0x{0:X2}, comando 0x{1:X2}: 0x{2:X8}", addr, cmd, r));
        }

        public void Pagina(int p)
        {
            if (p != 0 && p != 1) throw new Fermo("Pagina non valida");
            int r = 0, attiva = -1;
            for (int n = 0; n < 3; n++)
            {
                int x;
                r = bus.Xfer(0x36 + p, false, 0, 1, 0, out x);
                if (r != 0 && r != Nack) { Thread.Sleep(5); continue; }
                // Alcune memorie cambiano pagina senza confermare: vale la pagina letta dopo.
                Thread.Sleep(2);
                attiva = PaginaAttiva();
                if (attiva == p) return;
            }
            throw new Fermo(string.Format("Scelta pagina {0} non riuscita: 0x{1:X8}, pagina attiva {2}", p, r, attiva));
        }

        // Risposta di PawnIO quando nessun dispositivo conferma l'indirizzo.
        public const int Nack = unchecked((int)0x800701B1);

        // A 0x36 si risponde solo se e' attiva la pagina 0.
        public int PaginaAttiva()
        {
            int v, r = Leggi(0x36, 0, 1, out v);
            return r == 0 ? 0 : r == Nack ? 1 : -1;
        }

        public bool RispondeSicuro(int addr, out int errore)
        {
            errore = 0;
            for (int n = 0; n < 5; n++)
            {
                if (Risponde(addr, out errore)) return true;
                Thread.Sleep(5);
            }
            return false;
        }

        // Sola lettura: i registri A0-AF di un controller ENE valgono 0-15.
        public bool SembraEne(int addr)
        {
            if (Array.IndexOf(Indirizzi, addr) < 0) throw new Fermo("Indirizzo non ammesso");
            for (int i = 0; i < 16; i++)
            {
                int v;
                if (Leggi(addr, 0xA0 + i, 2, out v) != 0 || v != i) return false;
            }
            ene.Add(addr);
            return true;
        }

        void Punta(int addr, int reg)
        {
            if (!ene.Contains(addr)) throw new Fermo(string.Format("0x{0:X2} non riconosciuto come ENE", addr));
            int x, r = bus.Xfer(addr, false, 0x00, 3, ((reg << 8) & 0xFF00) | (reg >> 8), out x);
            if (r != 0) throw new Fermo(string.Format("ENE 0x{0:X2}: registro 0x{1:X4} non selezionato: 0x{2:X8}", addr, reg, r));
        }

        public int EneLeggi(int addr, int reg)
        {
            bus.Blocca();
            try { Punta(addr, reg); return LeggiByte(addr, 0x81); }
            finally { bus.Libera(); }
        }

        static bool Ammesso(int addr, int reg, int val)
        {
            if (reg == 0x80F8) return addr == 0x77 && val >= 0 && val <= 7;
            if (reg == 0x80F9) return addr == 0x77 && val >= 0xE0 && val <= 0xEC && (val & 1) == 0;
            if (reg == 0x8020) return val == 0 || val == 1;
            if (reg == 0x80A0) return val == 1;
            return (reg >= 0x8000 && reg < 0x800F) || (reg >= 0x8100 && reg < 0x811E);
        }

        public void EneScrivi(int addr, int reg, int val)
        {
            if (val < 0 || val > 255 || !Ammesso(addr, reg, val))
                throw new Fermo(string.Format("Scrittura non ammessa: 0x{0:X2} 0x{1:X4}={2:X2}", addr, reg, val));
            bus.Blocca();
            try
            {
                Punta(addr, reg);
                int x, r = bus.Xfer(addr, false, 0x01, 2, val, out x);
                if (r != 0) throw new Fermo(string.Format("ENE 0x{0:X2}: scrittura 0x{1:X4} non riuscita: 0x{2:X8}", addr, reg, r));
            }
            finally { bus.Libera(); }
            Thread.Sleep(2);
        }

        public void Dimentica(int addr) { ene.Remove(addr); }
    }

    public class Modulo { public int Slot; public byte[] Spd; public string Sigla; public bool Integro; }

    public class Controller { public int Addr; public string Nome; public int Led; public int Colori; }

    public class Prova
    {
        const int Attesi = 4;
        readonly Guardia g;
        readonly string cartella;
        readonly Action<string> log;
        public Prova(IBus b, string cartella, Action<string> log) { g = new Guardia(b); this.cartella = cartella; this.log = log; }

        static int Crc(byte[] d, int da, int n)
        {
            int c = 0;
            for (int i = 0; i < n; i++)
            {
                c ^= d[da + i] << 8;
                for (int k = 0; k < 8; k++) c = (c & 0x8000) != 0 ? (c << 1) ^ 0x1021 : c << 1;
                c &= 0xFFFF;
            }
            return c;
        }

        byte[] LeggiSpd(int addr)
        {
            var d = new byte[512];
            g.Blocca();
            try
            {
                try
                {
                    for (int p = 0; p < 2; p++)
                    {
                        g.Pagina(p);
                        for (int i = 0; i < 256; i++) d[p * 256 + i] = (byte)g.LeggiByte(addr, i);
                    }
                }
                catch (Fermo f) { log(string.Format("0x{0:X2}: {1}", addr, f.Message)); throw; }
                finally { g.Pagina(0); }
            }
            finally { g.Libera(); }
            return d;
        }

        static bool Uguali(byte[] a, byte[] b)
        {
            if (a.Length != b.Length) return false;
            for (int i = 0; i < a.Length; i++) if (a[i] != b[i]) return false;
            return true;
        }

        public List<Modulo> LeggiModuli()
        {
            var l = new List<Modulo>();
            for (int s = 0; s < 8; s++)
            {
                int e;
                g.Blocca();
                bool c;
                try { c = g.RispondeSicuro(0x50 + s, out e); } finally { g.Libera(); }
                if (!c) { log(string.Format("0x{0:X2}: nessun modulo (0x{1:X8})", 0x50 + s, e)); continue; }
                log(string.Format("0x{0:X2}: risponde, leggo i dati", 0x50 + s));
                byte[] a = LeggiSpd(0x50 + s), b = LeggiSpd(0x50 + s);
                if (!Uguali(a, b)) throw new Fermo(string.Format("0x{0:X2}: due letture diverse", 0x50 + s));
                var meta = new byte[256]; Array.Copy(a, 256, meta, 0, 256);
                var prima = new byte[256]; Array.Copy(a, prima, 256);
                if (Uguali(meta, prima)) throw new Fermo(string.Format("0x{0:X2}: le due meta' sono uguali", 0x50 + s));
                if (a[2] != 0x0C) throw new Fermo(string.Format("0x{0:X2}: non e' DDR4 ({1:X2})", 0x50 + s, a[2]));
                int k1 = Crc(a, 0, 126), k2 = Crc(a, 128, 126), t1 = a[126] | a[127] << 8, t2 = a[254] | a[255] << 8;
                var m = new Modulo { Slot = s, Spd = a, Sigla = Encoding.ASCII.GetString(a, 329, 20).Trim(' ', '\0') };
                foreach (char ch in m.Sigla)
                    if (!(char.IsLetterOrDigit(ch) || ch == '-')) throw new Fermo(string.Format("0x{0:X2}: sigla illeggibile", 0x50 + s));
                m.Integro = k1 == t1 && k2 == t2;
                log(string.Format("0x{0:X2}: {1}, controllo calcolato {2:X4}/{3:X4}, scritto {4:X4}/{5:X4}{6}", 0x50 + s, m.Sigla, k1, k2, t1, t2,
                    m.Integro ? "" : " DIVERSO"));
                l.Add(m);
            }
            if (l.Count != Attesi) throw new Fermo("Moduli letti: " + l.Count + ", attesi " + Attesi);
            return l;
        }

        string File_(Modulo m) { return Path.Combine(cartella, string.Format("spd-{0:X2}-{1}.bin", 0x50 + m.Slot, m.Sigla)); }

        public void Salva(List<Modulo> l)
        {
            foreach (var m in l)
            {
                string f = File_(m);
                if (File.Exists(f))
                {
                    if (!Uguali(File.ReadAllBytes(f), m.Spd)) throw new Fermo("Dati diversi dalla copia: " + f);
                    continue;
                }
                File.WriteAllBytes(f, m.Spd);
                if (!Uguali(File.ReadAllBytes(f), m.Spd)) throw new Fermo("Copia non riuscita: " + f);
            }
            log("Copie salvate e verificate: " + l.Count);
        }

        // Moduli uguali dovrebbero avere dati uguali, a parte produzione e numero di serie (320-328).
        void Differenze(List<Modulo> l)
        {
            for (int i = 0; i < l.Count; i++)
                for (int j = i + 1; j < l.Count; j++)
                {
                    if (l[i].Sigla != l[j].Sigla) continue;
                    var t = new StringBuilder();
                    for (int k = 0; k < 512; k++)
                        if ((k < 320 || k > 328) && l[i].Spd[k] != l[j].Spd[k])
                            t.Append(string.Format(" {0}:{1:X2}/{2:X2}", k, l[i].Spd[k], l[j].Spd[k]));
                    log(string.Format("Differenze 0x{0:X2}/0x{1:X2} (byte:valori):{2}", 0x50 + l[i].Slot, 0x50 + l[j].Slot, t.Length == 0 ? " nessuna" : t.ToString()));
                }
        }

        public void Confronta(List<Modulo> prima)
        {
            var ora = LeggiModuli();
            if (ora.Count != prima.Count) throw new Fermo("Numero di moduli cambiato");
            for (int i = 0; i < ora.Count; i++)
            {
                string f = File_(prima[i]);
                if (!File.Exists(f)) throw new Fermo("Manca la copia " + f);
                if (ora[i].Slot != prima[i].Slot || !Uguali(ora[i].Spd, File.ReadAllBytes(f)))
                    throw new Fermo("DATI DIVERSI DALLA COPIA: slot " + prima[i].Slot);
            }
            log("Dati di configurazione identici alla copia: " + ora.Count + " moduli");
        }

        string Testo(int addr, int reg)
        {
            var s = new StringBuilder();
            for (int i = 0; i < 16; i++)
            {
                int v = g.EneLeggi(addr, reg + i);
                if (v == 0) break;
                s.Append(v >= 32 && v < 127 ? (char)v : '?');
            }
            return s.ToString();
        }

        Controller Leggi(int addr)
        {
            if (Testo(addr, 0x1030).StartsWith("Micron")) { g.Dimentica(addr); log(string.Format("0x{0:X2}: Micron, escluso", addr)); return null; }
            var c = new Controller { Addr = addr, Nome = Testo(addr, 0x1000) };
            var t = new StringBuilder();
            for (int i = 0; i < 64; i++) { int v = g.EneLeggi(addr, 0x1C00 + i); if (i == 2) c.Led = v; t.Append(v.ToString("X2")).Append(' '); }
            c.Colori = c.Nome == "DIMM_LED-0102" || c.Nome == "DIMM_LED-0103" ? 0x8000 : c.Nome == "AUDA0-E6K5-0101" ? 0x8100 : 0;
            log(string.Format("0x{0:X2}: controller \"{1}\", {2} LED, diretto {3}, modo {4}", addr, c.Nome, c.Led,
                g.EneLeggi(addr, 0x8020), g.EneLeggi(addr, 0x8021)));
            log("  configurazione " + t);
            return c;
        }

        bool Presente(int a)
        {
            int e;
            g.Blocca();
            try { return g.RispondeSicuro(a, out e); } finally { g.Libera(); }
        }

        bool Ene(int a)
        {
            g.Blocca();
            try { return g.SembraEne(a); } finally { g.Libera(); }
        }

        public List<Controller> Cerca()
        {
            var l = new List<Controller>();
            foreach (int a in Guardia.Indirizzi)
            {
                if (!Presente(a)) continue;
                if (!Ene(a)) { log(string.Format("0x{0:X2}: risponde ma non e' ENE", a)); continue; }
                var c = Leggi(a);
                if (c != null) l.Add(c);
            }
            log("Controller ENE trovati: " + l.Count);
            return l;
        }

        // Dopo l'accensione tutti i controller stanno a 0x77: ognuno riceve un indirizzo suo.
        public List<Controller> Separa(List<Modulo> moduli)
        {
            var trovati = Cerca();
            var rgb = moduli.FindAll(m => m.Sigla.EndsWith("GTZR"));
            if (rgb.Count == 0) throw new Fermo("Nessun modulo GTZR");
            if (trovati.Exists(c => c.Addr == 0x77))
            {
                if (trovati.Count != 1) throw new Fermo("Controller sia a 0x77 sia altrove");
                Conosciuto(trovati[0]);
                trovati.Clear();
                int nuovo = 0x70;
                foreach (var m in rgb)
                {
                    while (nuovo < 0x77 && Presente(nuovo)) nuovo++;
                    if (nuovo == 0x77) throw new Fermo("Nessun indirizzo libero");
                    if (!Ene(0x77)) throw new Fermo("0x77 non risponde piu' come prima");
                    g.EneScrivi(0x77, 0x80F8, m.Slot);
                    g.EneScrivi(0x77, 0x80F9, nuovo << 1);
                    Thread.Sleep(50);
                    if (!Presente(nuovo) || !Ene(nuovo)) throw new Fermo(string.Format("Slot {0}: nessun controller a 0x{1:X2}", m.Slot, nuovo));
                    log(string.Format("Slot {0} spostato a 0x{1:X2}", m.Slot, nuovo));
                    trovati.Add(Leggi(nuovo));
                    nuovo++;
                }
                if (Presente(0x77)) throw new Fermo("0x77 risponde ancora");
            }
            if (trovati.Count != rgb.Count) throw new Fermo("Controller " + trovati.Count + ", moduli con luci " + rgb.Count);
            foreach (var c in trovati) Conosciuto(c);
            return trovati;
        }

        static void Conosciuto(Controller c)
        {
            if (c == null || c.Colori == 0) throw new Fermo("Controller sconosciuto");
            if (c.Led < 1 || c.Led > (c.Colori == 0x8000 ? 5 : 10)) throw new Fermo("Numero di LED inatteso: " + c.Led);
        }

        public void Colora(List<Controller> l, int r, int v, int b)
        {
            foreach (var c in l)
            {
                // I registri vogliono rosso, blu, verde.
                int[] rbg = { r, b, v };
                var prima = new StringBuilder();
                for (int i = 0; i < c.Led * 3; i++) prima.Append(g.EneLeggi(c.Addr, c.Colori + i).ToString("X2")).Append(' ');
                log(string.Format("0x{0:X2}: colori prima (rosso, blu, verde): {1}", c.Addr, prima));
                for (int i = 0; i < c.Led * 3; i++) g.EneScrivi(c.Addr, c.Colori + i, rbg[i % 3]);
                g.EneScrivi(c.Addr, 0x8020, 1);
                g.EneScrivi(c.Addr, 0x80A0, 1);
                Thread.Sleep(20);
                for (int i = 0; i < c.Led * 3; i++)
                    if (g.EneLeggi(c.Addr, c.Colori + i) != rbg[i % 3]) log(string.Format("0x{0:X2}: colore {1} riletto diverso", c.Addr, i));
                log(string.Format("0x{0:X2}: colore inviato, diretto {1}", c.Addr, g.EneLeggi(c.Addr, 0x8020)));
            }
        }

        public void Ripristina(List<Controller> l)
        {
            foreach (var c in l) { g.EneScrivi(c.Addr, 0x8020, 0); g.EneScrivi(c.Addr, 0x80A0, 1); }
            log("Effetto originale riattivato");
        }

        public void Esegui(string fase, int r, int v, int b)
        {
            var moduli = LeggiModuli();
            if (fase == "leggi")
            {
                Salva(moduli);
                Differenze(moduli);
                // Il controller si cerca solo se i moduli con le luci hanno dati integri.
                if (moduli.Exists(m => m.Sigla.EndsWith("GTZR") && !m.Integro)) throw new Fermo("Dati errati su un modulo con le luci");
                Cerca();
            }
            else if (fase == "colore" || fase == "ripristina")
            {
                foreach (var m in moduli) if (!File.Exists(File_(m))) throw new Fermo("Prima serve la fase leggi");
                Salva(moduli);
                try
                {
                    var l = Separa(moduli);
                    if (fase == "colore") Colora(l, r, v, b); else Ripristina(l);
                }
                finally { Confronta(moduli); }
            }
            else throw new Fermo("Fase sconosciuta");
            if (fase == "leggi") Confronta(moduli);
        }
    }

    public static class Avvio
    {
        public static bool Esegui(string modulo, string cartella, string fase, int r, int v, int b)
        {
            string f = Path.Combine(cartella, "prova-ram.log");
            Action<string> log = s => File.AppendAllText(f, DateTime.Now.ToString("HH:mm:ss.fff ") + s + Environment.NewLine);
            log("--- fase " + fase);
            try
            {
                using (var bus = new PawnBus(modulo)) new Prova(bus, cartella, log).Esegui(fase, r, v, b);
                log("ESITO: ok");
                return true;
            }
            catch (Exception e)
            {
                log("ESITO: fermato. " + (e is Fermo ? e.Message : e.ToString()));
                return false;
            }
        }
    }
}
