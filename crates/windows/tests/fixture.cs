// A throwaway window for live.rs. It writes its state to the file named in the first argument.
using System;
using System.Drawing;
using System.IO;
using System.Windows.Forms;

static class Fixture {
    [STAThread]
    static void Main(string[] args) {
        Application.EnableVisualStyles();
        var form = new Form { Text = "SkyDive test window", StartPosition = FormStartPosition.Manual, Location = new Point(240, 160), ClientSize = new Size(460, 300) };
        var notes = new TextBox { AccessibleName = "Notes", Multiline = true, Bounds = new Rectangle(20, 20, 420, 120) };
        var password = new TextBox { AccessibleName = "Password", UseSystemPasswordChar = true, Bounds = new Rectangle(20, 155, 420, 24) };
        var bold = new Button { Text = "Bold", Bounds = new Rectangle(20, 200, 120, 40) };
        var send = new Button { Text = "Send", Bounds = new Rectangle(160, 200, 120, 40) };
        var label = new Label { Text = "ready", Bounds = new Rectangle(20, 260, 420, 24) };
        int bolds = 0, sends = 0;
        // Writes shortly after the last change, and tries again if the file is being read.
        var timer = new Timer { Interval = 40 };
        timer.Tick += (s, e) => {
            try {
                File.WriteAllText(args[0], bolds + "\n" + sends + "\n" + password.Text.Length + "\n" + notes.Text.Replace("\r\n", "\n"));
                timer.Stop();
            } catch (IOException) { }
        };
        Action save = () => {
            label.Text = "bold " + bolds + ", sent " + sends;
            timer.Stop();
            timer.Start();
        };
        bold.Click += (s, e) => { bolds++; save(); };
        send.Click += (s, e) => { sends++; save(); };
        notes.TextChanged += (s, e) => save();
        password.TextChanged += (s, e) => save();
        form.Controls.AddRange(new Control[] { notes, password, bold, send, label });
        form.Shown += (s, e) => { form.Activate(); save(); };
        Application.Run(form);
    }
}
