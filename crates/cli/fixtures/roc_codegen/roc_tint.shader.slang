#language slang 2026

module roc_tint;

// Test: a pure-data parameter block is its own render-graph data, packed at
// its reflected offsets. Expected offsets in comments.

struct Tint {
    float4 color; // 0
}                 // size 16

ParameterBlock<Tint> tint;

[shader("vertex")]
float4 vertexMain(uint vertexId : SV_VertexID) : SV_Position {
    return float4(float(vertexId), 0.0, 0.0, 1.0);
}

[shader("fragment")]
float4 fragmentMain() : SV_Target {
    return tint.color;
}
