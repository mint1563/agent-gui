import config

def calculate_mandlebrot(width, height, x_min, x_max, y_min, y_max, max_iterations):
    """
    Calculates the number of iterations for each pixel in the Mandelbrot set grid.

    Args:
        width (int): The width of the output image/grid.
        height (int): The height of the output image/grid.
        x_min (float): Minimum real value (X-axis).
        x_max (float): Maximum real value (X-axis).
        y_min (float): Minimum imaginary value (Y-axis).
        y_max (float): Maximum imaginary value (Y-axis).
        max_iterations (int): Maximum number of iterations allowed.

    Returns:
        list[list[int]]: A 2D list where each element is the iteration count 
                          for the corresponding point.
    """
    results = []
    
    # Calculate step sizes
    dx = (x_max - x_min) / width
    dy = (y_max - y_min) / height

    for j in range(height):  # Iterate over rows (imaginary axis)
        row = []
        # Map row index j to the complex plane's imaginary coordinate Y
        y = y_min + j * dy
        
        for i in range(width):  # Iterate over columns (real axis)
            # Map column index i to the complex plane's real coordinate X
            x = x_min + i * dx
            
            # The constant C for this pixel
            c = complex(x, y)
            
            z = complex(0, 0)
            iteration = 0
            
            # Mandelbrot core loop: z_{n+1} = z_n^2 + c
            while abs(z) <= 2.0 and iteration < max_iterations:
                z = z*z + c
                iteration += 1
            
            row.append(iteration)
        
        results.append(row)
        
    return results

if __name__ == '__main__':
    # Example usage using constants from config.py
    print("--- Running Mandelbrot Calculation Test ---")
    
    # Use parameters defined in config.py
    W = config.WIDTH
    H = config.HEIGHT
    MIN_X = config.MIN_X
    MAX_X = config.MAX_X
    MIN_Y = config.MIN_Y
    MAX_Y = config.MAX_Y
    MAX_ITER = config.MAX_ITERATIONS
    
    # Calculate the grid
    mandlebrot_grid = calculate_mandlebrot(
        width=W, 
        height=H, 
        x_min=MIN_X, 
        x_max=MAX_X, 
        y_min=MIN_Y, 
        y_max=MAX_Y, 
        max_iterations=MAX_ITER
    )
    
    # Verification check (e.g., checking a corner value)
    # The top-left pixel (0, 0) should be calculated based on MIN_X and MAX_Y/HEIGHT
    top_left_iteration = mandlebrot_grid[0][0]
    print(f"Grid dimensions: {len(mandlebrot_grid)} rows x {len(mandlebrot_grid[0])} columns")
    print(f"Iteration count for top-left pixel (config range): {top_left_iteration}")