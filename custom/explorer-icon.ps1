# Writes out\rust-explorer.exe: the WinRust file manager ($Source: the installed one, or the one just built) with the icon of this PC's own C:\Windows\explorer.exe.
# The icon belongs to Microsoft, so it is read from the local Windows and never stored in this repository. No admin needed.
param([string]$Source = "$env:ProgramFiles\rust-explorer\rust-explorer.exe", [string]$Out = "$PSScriptRoot\out\rust-explorer.exe")
$ErrorActionPreference = 'Stop'
Add-Type -TypeDefinition @'
using System;using System.Runtime.InteropServices;
public class IconRes{
 delegate bool NameCb(IntPtr m,IntPtr t,IntPtr n,IntPtr l);
 [DllImport("kernel32",CharSet=CharSet.Unicode,SetLastError=true)]static extern IntPtr LoadLibraryExW(string f,IntPtr h,uint fl);
 [DllImport("kernel32")]static extern bool FreeLibrary(IntPtr h);
 [DllImport("kernel32",CharSet=CharSet.Unicode)]static extern bool EnumResourceNamesW(IntPtr m,IntPtr t,NameCb c,IntPtr l);
 [DllImport("kernel32",CharSet=CharSet.Unicode)]static extern IntPtr FindResourceW(IntPtr m,IntPtr n,IntPtr t);
 [DllImport("kernel32")]static extern IntPtr LoadResource(IntPtr m,IntPtr r);
 [DllImport("kernel32")]static extern IntPtr LockResource(IntPtr r);
 [DllImport("kernel32")]static extern uint SizeofResource(IntPtr m,IntPtr r);
 [DllImport("kernel32",CharSet=CharSet.Unicode,SetLastError=true)]static extern IntPtr BeginUpdateResourceW(string f,bool del);
 [DllImport("kernel32",CharSet=CharSet.Unicode,SetLastError=true)]static extern bool UpdateResourceW(IntPtr h,IntPtr t,IntPtr n,ushort l,byte[] d,uint c);
 [DllImport("kernel32",SetLastError=true)]static extern bool EndUpdateResourceW(IntPtr h,bool discard);
 static byte[] Get(IntPtr m,IntPtr t,IntPtr n){var r=FindResourceW(m,n,t);if(r==IntPtr.Zero)return null;var b=new byte[SizeofResource(m,r)];Marshal.Copy(LockResource(LoadResource(m,r)),b,0,b.Length);return b;}
 // Replaces icon group 1 of dst with the first icon group of src.
 public static void Patch(string src,string dst){
  var m=LoadLibraryExW(src,IntPtr.Zero,0x22);if(m==IntPtr.Zero)throw new Exception("cannot read "+src);byte[] g=null;
  EnumResourceNamesW(m,(IntPtr)14,(a,t,n,l)=>{g=Get(m,t,n);return false;},IntPtr.Zero);if(g==null)throw new Exception("no icon in "+src);
  var h=BeginUpdateResourceW(dst,false);if(h==IntPtr.Zero)throw new Exception("cannot edit "+dst);bool ok=true;int c=BitConverter.ToUInt16(g,4);
  for(int i=0;i<c;i++){ushort id=BitConverter.ToUInt16(g,18+14*i),nid=(ushort)(500+i);var b=Get(m,(IntPtr)3,(IntPtr)id);ok&=b!=null&&UpdateResourceW(h,(IntPtr)3,(IntPtr)nid,1033,b,(uint)b.Length);BitConverter.GetBytes(nid).CopyTo(g,18+14*i);}
  ok&=UpdateResourceW(h,(IntPtr)14,(IntPtr)1,1033,g,(uint)g.Length);ok&=EndUpdateResourceW(h,!ok);FreeLibrary(m);if(!ok)throw new Exception("icon update failed");}
}
'@
New-Item -ItemType Directory -Force (Split-Path $Out) | Out-Null
Copy-Item $Source $Out -Force
[IconRes]::Patch("$env:SystemRoot\explorer.exe", $Out)
"$Out $((Get-FileHash $Out).Hash)"
