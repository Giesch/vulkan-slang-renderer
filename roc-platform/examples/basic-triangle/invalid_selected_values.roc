# Not an example: a draw selected from a two-graph set, drawn with the other
# graph's frame value. `roc check` must fail with a type mismatch at the
# `draw` call.
app [game] { pf: platform "../../platform/main.roc" }

import pf.Game
import pf.GraphSet
import pf.RasterState
import pf.RenderGraph
import pf.ResourcePlanner
import pf.ShaderReflection exposing [Float4x4]

import Generated/BasicTriangle

game : Game
game = Game.new({ init!, graphs: both, draw })

init! : {} => Game.Init
init! = |_| Game.Init.titled("invalid selected values")

both = GraphSet.map2(graphs, single, |pair, one| { pair, one })

selected = both.select(|registered| registered.pair)

draw = |_frame| selected.draw(zero)

vertex = { position: { x: 0.0, y: 0.0, z: 0.0 }, color: { x: 0.0, y: 0.0, z: 0.0 } }

(Ok(graphs), Ok(single)) = {
	var $planner = ResourcePlanner.empty
	($planner, vertices) = $planner.singleton_buffer(
		"vertices",
		BasicTriangle.Vertex.packer,
		[vertex, vertex, vertex],
	)
	($planner, indices) = $planner.index_buffer("indices", [0, 1, 2], 3)
	buffers = { vertices, indices }
	($planner, first) = draw_triangle($planner, "first", buffers)
	($planner, second) = draw_triangle($planner, "second", buffers)
	pair = RenderGraph.new($planner, RenderGraph.from_tuple_2((first, second))).map_ok(GraphSet.single)
	($planner, third) = draw_triangle($planner, "third", buffers)

	(pair, RenderGraph.new($planner, third).map_ok(GraphSet.single))
}

## The triangle's vertex and index buffers.
TriangleBuffers : {
	vertices : ResourcePlanner.SingletonSlot(BasicTriangle.Vertex),
	indices : ResourcePlanner.IndexBufferSlot,
}

## Declares a uniform buffer and a pipeline that reads it, and draws the
## triangle with them, so each draw takes its own frame value.
draw_triangle : ResourcePlanner, Str, TriangleBuffers -> (ResourcePlanner, RenderGraph(BasicTriangle.TriangleParamsData))
draw_triangle = |planner, name, buffers| {
	var $planner = planner
	($planner, params) = $planner.uniform_buffer(name, BasicTriangle.params)
	($planner, pipeline) = $planner.graphics_pipeline(
		{ name, shader: BasicTriangle.shader, uniform: params, raster: RasterState.default },
	)
	bindings = { vertices: buffers.vertices.addr() }
	node = RenderGraph.draw_indexed(pipeline, buffers.indices, params, bindings)

	($planner, node)
}

zero : BasicTriangle.TriangleParamsData
zero = {
	matrix : Float4x4
	matrix = {
		row_0: { x: 0.0, y: 0.0, z: 0.0, w: 0.0 },
		row_1: { x: 0.0, y: 0.0, z: 0.0, w: 0.0 },
		row_2: { x: 0.0, y: 0.0, z: 0.0, w: 0.0 },
		row_3: { x: 0.0, y: 0.0, z: 0.0, w: 0.0 },
	}

	{ mvp: { model: matrix, view: matrix, proj: matrix } }
}
