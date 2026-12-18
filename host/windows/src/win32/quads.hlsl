// Whole-pixel coverage. Bounds locate the original corners even when the
// visible rectangle is smaller. Keep doubled centres integral.
struct Fragment {
    float4 position : SV_Position;
    nointerpolation int4 bounds : BOUNDS;
    nointerpolation int radius : RADIUS;
    nointerpolation uint rgba : RGBA;
};

Fragment vertex(uint index : SV_VertexID, int4 bounds : BOUNDS, int4 clipBox : LIMITS,
                int radius : RADIUS, uint rgba : RGBA, float2 scale : SCALE) {
    clipBox.zw += clipBox.xy;
    bounds.zw += bounds.xy;
    int2 edge = int2((index & 1) ? clipBox.z : clipBox.x,
                     (index & 2) ? clipBox.w : clipBox.y);
    Fragment result;
    result.position = float4(edge * scale + float2(-1, 1), 0, 1);
    result.bounds = bounds;
    result.radius = radius;
    result.rgba = rgba;
    return result;
}

Texture2D<uint> strike : register(t0);

float4 pixel(Fragment fragment) : SV_Target {
    if (fragment.radius < 0) {
        uint scale = (fragment.bounds.z - fragment.bounds.x) / 16;
        uint2 cell = uint2(int2(fragment.position.xy) - fragment.bounds.xy) / scale;
        uint row = strike.Load(int3(cell.y, ~fragment.radius, 0));
        if ((row & (0x8000u >> cell.x)) == 0) {
            discard;
        }
    } else {
        int2 centre = int2(fragment.position.xy) * 2 + 1;
        int diameter = 2 * fragment.radius;
        int2 delta = max(0, max(fragment.bounds.xy * 2 + diameter - centre,
                                centre - (fragment.bounds.zw * 2 - diameter)));
        if (delta.x * delta.x + delta.y * delta.y > diameter * diameter) {
            discard;
        }
    }
    uint c = fragment.rgba;
    return float4(c >> 24, (c >> 16) & 255, (c >> 8) & 255, 255) / 255.0;
}
