namespace Installer
{
    internal static class Program
    {
        /// <summary>
        /// Arguments are only passed when the installer restarts itself as administrator:
        /// the choices made so far (see <see cref="InstallerContext.ToArgs"/>).
        /// </summary>
        [STAThread]
        static void Main(string[] args)
        {
            ApplicationConfiguration.Initialize();
            InstallerContext ctx = InstallerContext.FromArgs(args, out int startPage);
            Application.Run(new MainForm(ctx, startPage));
        }
    }
}