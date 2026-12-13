$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName PresentationFramework
$root = $env:DISKMANAGEMENT_VIEW_ROOT
$parent = Get-Process -Id ([int]$env:DISKMANAGEMENT_VIEW_PARENT) -ErrorAction SilentlyContinue
$window = New-Object Windows.Window
$window.Title = 'DiskManagement - Locked file viewer'
if ($env:DISKMANAGEMENT_VIEW_ICON) {
    Add-Type -AssemblyName System.Drawing
    try {
        $icon = [System.Drawing.Icon]::ExtractAssociatedIcon($env:DISKMANAGEMENT_VIEW_ICON)
        if ($null -ne $icon) {
            try {
                $window.Icon = [Windows.Interop.Imaging]::CreateBitmapSourceFromHIcon(
                    $icon.Handle, [Windows.Int32Rect]::Empty,
                    [Windows.Media.Imaging.BitmapSizeOptions]::FromEmptyOptions())
            } finally { $icon.Dispose() }
        }
    } catch {}
}
$window.Width = 860
$window.Height = 620
$window.WindowStartupLocation = 'CenterScreen'
$panel = New-Object Windows.Controls.DockPanel
$header = New-Object Windows.Controls.StackPanel
$header.Margin = '12'
[Windows.Controls.DockPanel]::SetDock($header, 'Top')
$null = $panel.Children.Add($header)
$close = New-Object Windows.Controls.Button
$close.Content = 'Close and lock'
$close.HorizontalAlignment = 'Right'
$close.Padding = '12,6'
$close.Add_Click({ $window.Close() })
$null = $header.Children.Add($close)
$files = New-Object Windows.Controls.ComboBox
$files.Margin = '0,8,0,0'
$files.DisplayMemberPath = 'Label'
$null = $header.Children.Add($files)
$status = New-Object Windows.Controls.TextBlock
$status.Margin = '0,8,0,0'
$status.TextWrapping = 'Wrap'
$null = $header.Children.Add($status)
$media = New-Object Windows.Controls.MediaElement
$media.LoadedBehavior = 'Manual'
$media.UnloadedBehavior = 'Close'
$media.Stretch = 'Uniform'
$play = New-Object Windows.Controls.Button
$play.Content = 'Pause'
$play.HorizontalAlignment = 'Left'
$play.Padding = '12,6'
$play.Visibility = 'Collapsed'
$play.Add_Click({
    if ($play.Content -eq 'Pause') { $media.Pause(); $play.Content = 'Play' }
    else { $media.Play(); $play.Content = 'Pause' }
})
$null = $header.Children.Add($play)
$media.Add_MediaFailed({ $status.Text = 'Windows could not play this file. Its codec may be unavailable.' })
$image = New-Object Windows.Controls.Image
$image.Stretch = 'Uniform'
$body = New-Object Windows.Controls.Grid
$null = $body.Children.Add($image)
$null = $body.Children.Add($media)
$null = $panel.Children.Add($body)
$window.Content = $panel
$files.Add_SelectionChanged({
    $media.Close()
    $media.Source = $null
    $media.Visibility = 'Collapsed'
    $play.Visibility = 'Collapsed'
    $image.Source = $null
    $status.Text = ''
    $item = $files.SelectedItem
    if ($null -eq $item) { return }
    try {
        $uri = [uri]::new($item.Path)
        switch -Regex ($item.Extension) {
            '^\.(jpg|jpeg|png|gif|bmp|tiff?)$' {
                $bitmap = New-Object Windows.Media.Imaging.BitmapImage
                $bitmap.BeginInit()
                $bitmap.CacheOption = 'OnLoad'
                $bitmap.DecodePixelWidth = 1600
                $bitmap.UriSource = $uri
                $bitmap.EndInit()
                $image.Source = $bitmap
            }
            '^\.(mp4|mov|m4v|wmv|avi|mp3|wav|wma|m4a)$' {
                $media.Visibility = 'Visible'
                $media.Source = $uri
                $media.Play()
                $play.Content = 'Pause'
                $play.Visibility = 'Visible'
            }
            default { $status.Text = 'This file type has no private viewer.' }
        }
    } catch { $status.Text = 'Windows could not preview this file.' }
})
foreach ($file in [IO.Directory]::EnumerateFiles($root, '*', [IO.SearchOption]::AllDirectories)) {
    $null = $files.Items.Add([pscustomobject]@{
        Label = $file.Substring($root.Length + 1)
        Path = $file
        Extension = [IO.Path]::GetExtension($file)
    })
}
if ($files.Items.Count -gt 0) { $files.SelectedIndex = 0 }
else { $status.Text = 'This folder contains no files.' }
$timer = New-Object Windows.Threading.DispatcherTimer
$timer.Interval = [TimeSpan]::FromSeconds(1)
$timer.Add_Tick({
    if ($null -eq $parent -or $parent.HasExited) { $window.Close() }
})
$window.Add_Closed({ $timer.Stop(); $media.Close(); $image.Source = $null })
$timer.Start()
try { $null = $window.ShowDialog() }
finally {
    if ($null -eq $parent -or $parent.HasExited) {
        [IO.Directory]::Delete($root, $true)
    }
}
