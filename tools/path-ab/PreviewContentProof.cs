using System;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
public static class PreviewContentProof {
    [StructLayout(LayoutKind.Sequential)] struct RECT { public int Left,Top,Right,Bottom; }
    [StructLayout(LayoutKind.Sequential)] struct PT { public int X,Y; }
    [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr h,out RECT r);
    [DllImport("user32.dll")] static extern bool ClientToScreen(IntPtr h,ref PT p);
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(PT p);
    [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr h,uint flags);
    public static void Fixture(string file) {
        using(var b=new Bitmap(480,320,PixelFormat.Format32bppRgb))
        using(var g=Graphics.FromImage(b)) {
            g.FillRectangle(Brushes.Magenta,0,0,240,160);
            g.FillRectangle(Brushes.Lime,240,0,240,160);
            g.FillRectangle(Brushes.Blue,0,160,240,160);
            g.FillRectangle(Brushes.OrangeRed,240,160,240,160);
            b.Save(file,ImageFormat.Png);
        }
    }
    // Pixel proof of all four known fixture quadrants in the actual on-screen
    // owned DirectLook preview. A caption, loader, or window alone cannot pass.
    // Returns color grid counts only, never inspects anything outside the client.
    public static int[] Check(IntPtr h) {
       RECT r; var o=new PT();
       if(!GetClientRect(h,out r)||!ClientToScreen(h,ref o)||r.Right<80||r.Bottom<80||r.Right>2048||r.Bottom>2048)
           return null;
       var count=new int[4]; var sumX=new long[4]; var sumY=new long[4];
       using(var b=new Bitmap(r.Right,r.Bottom,PixelFormat.Format32bppRgb)) {
         using(var g=Graphics.FromImage(b)) g.CopyFromScreen(o.X,o.Y,0,0,b.Size);
         for(int y=15;y<r.Bottom-10;y+=8) for(int x=10;x<r.Right-10;x+=8) {
           var c=b.GetPixel(x,y); int i=-1;
           if(c.R>=190&&c.B>=190&&c.G<=65) i=0;
           else if(c.G>=190&&c.R<=65&&c.B<=65) i=1;
           else if(c.B>=190&&c.R<=65&&c.G<=65) i=2;
           else if(c.R>=190&&c.G>=35&&c.G<=150&&c.B<=65) i=3;
           if(i<0) continue;
           var p=new PT{X=o.X+x,Y=o.Y+y};
           if(GetAncestor(WindowFromPoint(p),2)!=h) continue;
           count[i]++; sumX[i]+=x; sumY[i]+=y;
         }
       }
       for(int i=0;i<4;i++) if(count[i]<15)return null;
       // Spatial arrangement distinguishes it from random toolbar icons.
       double a=sumX[0]/(double)count[0], bX=sumX[1]/(double)count[1], cX=sumX[2]/(double)count[2], dX=sumX[3]/(double)count[3];
       double aY=sumY[0]/(double)count[0], bY=sumY[1]/(double)count[1], cY=sumY[2]/(double)count[2], dY=sumY[3]/(double)count[3];
       if(bX-a<25||dX-cX<25||cY-aY<25||dY-bY<25) return null;
       return count;
    }
}