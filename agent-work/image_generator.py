import numpy as np
from PIL import Image

def color_map(iterations, max_iter):
    """
    Maps iteration count to an RGB color tuple.
    Higher iterations map to darker blue tones.
    """
    # Normalize iterations (0 to 1) based on max_iter
    normalized = iterations / max_iter if max_iter > 0 else 0
    
    # Simple coloring scheme: Blue gradient
    # Low iterations (close to 0 or divergence quickly) -> lighter colors/whiteish
    # High iterations (slow divergence) -> deep blue
    
    # We use a smooth transition from light gray/cyan to dark blue
    r = int(50 + 150 * normalized)  # Red component increases slightly with iterations
    g = int(50 + 150 * normalized)  # Green component increases slightly with iterations
    b = int(100 + 200 * normalized) # Blue component dominates and increases significantly
    
    return (r, g, b)

def generate_mandlebrot_image(iteration_data: np.ndarray, width: int, height: int, max_iterations: int, output_filename: str = 'mandlebrot_output.png'):
    """
    Generates the Mandelbrot image from iteration count data and saves it as PNG.

    Args:
        iteration_data: 2D numpy array where each element is the escape time for that pixel.
        width: The width of the resulting image.
        height: The height of the resulting image.
        max_iterations: The maximum number of iterations used in calculation.
        output_filename: The name of the file to save the image to.
    """
    if iteration_data.shape != (height, width):
        raise ValueError("Iteration data dimensions do not match specified width and height.")

    print(f"Generating image of size {width}x{height}...")
    
    # Create a list of RGB tuples for every pixel
    pixel_colors = []
    for y in range(height):
        row_colors = []
        for x in range(width):
            iterations = iteration_data[y, x]
            color = color_map(iterations, max_iterations)
            row_colors.append(color)
        pixel_colors.append(tuple(row_colors)) # Store row as tuple of colors

    # Create PIL Image object
    img = Image.new('RGB', (width, height))
    img.putdata([c for row in pixel_colors for c in row])
    
    # Save the image
    try:
        img.save(output_filename)
        print(f"Successfully saved Mandelbrot output to '{output_filename}'")
    except Exception as e:
        print(f"Error saving image: {e}")


# --- Example Usage Simulation ---
if __name__ == '__main__':
    # NOTE: In a real pipeline, this data would be loaded from T2's output file.
    WIDTH = 800
    HEIGHT = 600
    MAX_ITERATIONS = 100
    
    # Simulate receiving the calculation results (a random array for testing structure)
    # Replace this with actual loading logic if needed.
    simulated_iteration_data = np.random.randint(0, MAX_ITERATIONS + 1, size=(HEIGHT, WIDTH), dtype=np.int32)
    
    # Run the generator
    generate_mandlebrot_image(
        iteration_data=simulated_iteration_data, 
        width=WIDTH, 
        height=HEIGHT, 
        max_iterations=MAX_ITERATIONS
    )