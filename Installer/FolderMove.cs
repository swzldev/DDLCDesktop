namespace Installer
{
    internal static class FolderMove
    {
        /// <summary>
        /// Moves a folder like <see cref="Directory.Move"/>, but also works across drives
        /// (e.g. DDLC in a Steam library on D: and DDLCDesktop installed on C:), where it
        /// copies everything and then deletes the source.
        /// </summary>
        public static void Move(string source, string destination)
        {
            if (string.Equals(Path.GetPathRoot(Path.GetFullPath(source)), Path.GetPathRoot(Path.GetFullPath(destination)), StringComparison.OrdinalIgnoreCase))
            {
                try
                {
                    Directory.Move(source, destination);
                    return;
                }
                catch (IOException) when (!Directory.Exists(destination))
                {
                    // Same drive letter but a different volume (e.g. a mounted folder): copy instead.
                }
            }

            Copy(source, destination);
            Directory.Delete(source, true);
        }

        private static void Copy(string source, string destination)
        {
            Directory.CreateDirectory(destination);
            foreach (string file in Directory.GetFiles(source))
            {
                File.Copy(file, Path.Combine(destination, Path.GetFileName(file)), overwrite: true);
            }
            foreach (string folder in Directory.GetDirectories(source))
            {
                Copy(folder, Path.Combine(destination, Path.GetFileName(folder)));
            }
        }
    }
}
