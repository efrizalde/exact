package android.graphics;

public class Shader {
    public enum TileMode {
        CLAMP,
        REPEAT,
        MIRROR
    }

    private Matrix localMatrix;

    public Shader() {}

    public void setLocalMatrix(Matrix localM) {
        this.localMatrix = localM != null ? new Matrix(localM) : null;
    }

    public boolean getLocalMatrix(Matrix localM) {
        if (localMatrix == null) return false;
        localM.set(localMatrix);
        return true;
    }

    int sample(float x, float y) {
        return 0;
    }
}
