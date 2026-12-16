package nl.flunkcie.flunkiebal;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.Matrix;
import android.media.ExifInterface;
import android.net.Uri;
import android.util.Base64;

import java.io.ByteArrayOutputStream;
import java.io.InputStream;

/** A profile picture from a picked image: the middle square, upright, PX pixels a side, as a base64 PNG
 *  (what the game sends the server, `ToServer::Pic`). */
final class Pics {
    /** `proto::PIC_PX` */
    static final int PX = 96;

    static String load(Context c, Uri uri) throws Exception {
        // how big it is first, so a 12-megapixel photo isn't decoded whole
        BitmapFactory.Options o = new BitmapFactory.Options();
        o.inJustDecodeBounds = true;
        try (InputStream in = c.getContentResolver().openInputStream(uri)) {
            BitmapFactory.decodeStream(in, null, o);
        }
        int side = Math.min(o.outWidth, o.outHeight);
        if (side <= 0) return null;
        BitmapFactory.Options d = new BitmapFactory.Options();
        d.inSampleSize = 1;
        while (side / (d.inSampleSize * 2) >= PX * 2) d.inSampleSize *= 2;
        Bitmap b;
        try (InputStream in = c.getContentResolver().openInputStream(uri)) {
            b = BitmapFactory.decodeStream(in, null, d);
        }
        if (b == null) return null;
        // a camera's photo says which way is up
        int turn = 0;
        try (InputStream in = c.getContentResolver().openInputStream(uri)) {
            switch (new ExifInterface(in).getAttributeInt(ExifInterface.TAG_ORIENTATION, ExifInterface.ORIENTATION_NORMAL)) {
                case ExifInterface.ORIENTATION_ROTATE_90: turn = 90; break;
                case ExifInterface.ORIENTATION_ROTATE_180: turn = 180; break;
                case ExifInterface.ORIENTATION_ROTATE_270: turn = 270; break;
            }
        } catch (Exception ignored) {
        }
        int s = Math.min(b.getWidth(), b.getHeight());
        Matrix m = new Matrix();
        m.postRotate(turn);
        m.postScale((float) PX / s, (float) PX / s);
        Bitmap sq = Bitmap.createBitmap(b, (b.getWidth() - s) / 2, (b.getHeight() - s) / 2, s, s, m, true);
        ByteArrayOutputStream out = new ByteArrayOutputStream();
        sq.compress(Bitmap.CompressFormat.PNG, 100, out);
        return Base64.encodeToString(out.toByteArray(), Base64.NO_WRAP);
    }
}
