# Append-only runner evidence. Do not send PowerShell or provider objects to a JSON serializer.
function QA-ScalarText([object]$Value){
  if($null -eq $Value){return '~'}
  $v=$Value.PSObject.BaseObject
  if($v -is [System.String]){
    # Strip the wrapper, preserve text without allowing a tab/newline to forge another record.
    return $v.Replace('%','%25').Replace('~','%7E').Replace("`t",'%09').Replace("`r",'%0D').Replace("`n",'%0A')
  }
  if($v -is [System.Boolean]){return $v.ToString().ToLowerInvariant()}
  if($v -is [System.Int32] -or $v -is [System.Int64] -or $v -is [System.UInt32] -or $v -is [System.UInt64] -or
       $v -is [System.Double] -or $v -is [System.Decimal] -or $v -is [System.Single]){
    if($v -is [System.Double] -or $v -is [System.Single]){
      if([System.Double]::IsInfinity([double]$v) -or [System.Double]::IsNaN([double]$v)){throw 'Nonfinite numeric record'}
    }
    return $v.ToString([System.Globalization.CultureInfo]::InvariantCulture)
  }
  throw ('QA reporter only accepts scalar values, got '+$v.GetType().FullName)
}
function Open-QAWriter([string]$Path) {
  $stream=[System.IO.File]::Open($Path,[System.IO.FileMode]::CreateNew,[System.IO.FileAccess]::Write,[System.IO.FileShare]::Read)
  try {
    $writer=[System.IO.StreamWriter]::new($stream,[System.Text.UTF8Encoding]::new($false),4096,$false)
    $writer.AutoFlush=$true
    return $writer
  } catch {$stream.Dispose();throw}
}
function QA-Write([System.IO.StreamWriter]$Writer,[string]$Event,[System.Collections.IDictionary]$Values){
  if($Event -cnotmatch '^[A-Za-z_][A-Za-z0-9_]*$'){throw 'Invalid QA event key'}
  $parts=[System.Collections.Generic.List[string]]::new()
  $parts.Add($Event)
  foreach($Key in $Values.Keys){
    if($Key -isnot [System.String] -or $Key -cnotmatch '^[A-Za-z_][A-Za-z0-9_]*$'){throw 'Invalid QA field key'}
    $parts.Add($Key+'='+(QA-ScalarText $Values[$Key]))
  }
  # Validate the entire record first. One append, no document rewrite or reflection.
  $Writer.WriteLine([System.String]::Join([string][char]9,$parts.ToArray()))
}
